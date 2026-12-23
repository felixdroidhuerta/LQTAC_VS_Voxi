"""Qwen3-TTS en CPU con OpenVINO, sin PyTorch.

VS Voxi lo usa para las voces predefinidas (Qwen3-TTS CustomVoice) y para clonar (Qwen3-TTS Base).
Los modelos se exportan a OpenVINO con build/build-qwen-component.ps1:

  engine/runtime/models/qwen3-customvoice-openvino   voces predefinidas (serena, ryan…)
  engine/runtime/models/qwen3-base-openvino          clonación con muestra y transcripción

Solo necesita openvino-genai, numpy y soundfile. Imprime LQTAC_BACKEND=OpenVINO · CPU, que VS Voxi
muestra en el panel «Última locución», y LQTAC_LOAD_SECONDS=…, lo que ha tardado en cargar.
El programa lleva su propia copia de este script y la usa en lugar de la del componente.
"""
import argparse
import hashlib
import os
import time
from pathlib import Path

MODELS = Path(__file__).resolve().parents[1] / "runtime" / "models"
SAMPLE_RATE = 24000


def parse_args():
    parser = argparse.ArgumentParser(description="Genera audio con Qwen3-TTS y OpenVINO en CPU.")
    parser.add_argument("--text", required=True)
    parser.add_argument("--output", required=True)
    parser.add_argument("--speaker", default="serena")
    parser.add_argument("--language", default="Spanish")
    parser.add_argument("--model", default="")
    parser.add_argument("--instruct", default="")
    parser.add_argument("--ref-audio", default="")
    parser.add_argument("--ref-text", default="")
    # Archivo .npz con la voz de la muestra ya analizada; se crea la primera vez.
    parser.add_argument("--voice-cache", default="")
    # Se aceptan por compatibilidad; este script solo usa OpenVINO en CPU.
    parser.add_argument("--backend", default="openvino-cpu")
    parser.add_argument("--ov-model-dir", default="")
    return parser.parse_args()


def model_dir(args, clone):
    if args.ov_model_dir:
        return Path(args.ov_model_dir)
    variable = "LQTAC_QWEN_OV_MODEL" if clone else "LQTAC_QWEN_OV_CUSTOMVOICE"
    if os.environ.get(variable):
        return Path(os.environ[variable])
    return MODELS / ("qwen3-base-openvino" if clone else "qwen3-customvoice-openvino")


def reference_audio(path):
    """Muestra en mono a 24 kHz (VS Voxi ya la prepara así; si no, se remuestrea aquí)."""
    import numpy as np
    import soundfile as sf

    audio, rate = sf.read(path, dtype="float32")
    if audio.ndim == 2:
        audio = audio.mean(axis=1)
    if rate != SAMPLE_RATE:
        length = int(round(len(audio) * SAMPLE_RATE / rate))
        audio = np.interp(np.linspace(0, len(audio) - 1, length), np.arange(len(audio)), audio).astype("float32")
    seconds = len(audio) / SAMPLE_RATE
    if not 3 <= seconds <= 12.5:
        raise ValueError(
            "Qwen3 Base necesita una muestra de 3 a 12 segundos con la transcripción exacta "
            f"de ese fragmento (esta dura {seconds:.1f} s)."
        )
    return np.ascontiguousarray(audio, dtype=np.float32)


def voice_key(audio, folder):
    """Cambia si cambia la muestra o el modelo que la analiza."""
    key = hashlib.sha256(audio.tobytes())
    for name in ("openvino_codec_encoder.bin", "openvino_speaker_encoder.bin"):
        key.update(str((folder / name).stat().st_size).encode())
    return key.hexdigest()


def load_voice(path, key):
    import numpy as np

    try:
        with np.load(path) as saved:
            if str(saved["key"]) == key:
                return np.ascontiguousarray(saved["codes"]), np.ascontiguousarray(saved["speaker"])
    except Exception:  # no existe todavía o está dañado: se vuelve a analizar
        pass
    return None


def save_voice(path, key, result):
    import numpy as np

    temporary = f"{path}.tmp"
    try:
        with open(temporary, "wb") as file:
            np.savez(file, key=key, codes=np.array(result.ref_codec_ids.data), speaker=np.array(result.speaker_embedding.data))
        os.replace(temporary, path)
    except Exception as error:  # sin la copia todo funciona igual, solo que más despacio
        print(f"No se pudo guardar la voz analizada: {error}")


def main():
    started = time.monotonic()
    args = parse_args()
    clone = bool(args.ref_audio and args.ref_text)
    folder = model_dir(args, clone)
    if not (folder / "openvino_talker_model.xml").is_file():
        kind = "de clonación (Qwen3 Base)" if clone else "de voces predefinidas (Qwen3 CustomVoice)"
        raise RuntimeError(f"Falta el modelo {kind} exportado a OpenVINO en {folder}")

    import numpy as np
    import openvino as ov
    import openvino_genai as genai
    import soundfile as sf

    language = "Spanish" if args.language.lower() in ("", "auto") else args.language
    pipe = genai.Text2SpeechPipeline(str(folder), "CPU")
    print(f"LQTAC_LOAD_SECONDS={time.monotonic() - started:.1f}")
    options = {"language": language}
    key = ""
    if clone:
        audio = reference_audio(args.ref_audio)
        options["ref_text"] = args.ref_text.strip()
        # Analizar la muestra ocupa más de 1 GB; con la voz guardada no hace falta repetirlo.
        key = voice_key(audio, folder) if args.voice_cache else ""
        voice = load_voice(args.voice_cache, key) if key else None
        if voice:
            options["ref_codec_ids"], options["speaker_embedding"] = ov.Tensor(voice[0]), ov.Tensor(voice[1])
            key = ""
        else:
            options["ref_audio"] = ov.Tensor(audio)
    else:
        options["speaker"] = args.speaker.strip() or "serena"
        if args.instruct.strip():
            options["instruct"] = args.instruct.strip()
    result = pipe.generate(args.text, **options)
    if key:
        save_voice(args.voice_cache, key, result)
    speech = np.array(result.speeches[0].data).reshape(-1)
    if speech.size == 0:
        raise RuntimeError("Qwen3-TTS no devolvió audio")
    output = Path(args.output)
    output.parent.mkdir(parents=True, exist_ok=True)
    sf.write(str(output), speech, result.output_sample_rate)
    print("LQTAC_BACKEND=OpenVINO · CPU")
    print(f"OK OpenVINO CPU {output}")


if __name__ == "__main__":
    main()
