"""Qwen3-TTS en CPU con OpenVINO, sin PyTorch.

VS Voxi lo usa para las voces predefinidas (Qwen3-TTS CustomVoice) y para clonar (Qwen3-TTS Base).
Los modelos se exportan a OpenVINO con build/build-qwen-component.ps1:

  engine/runtime/models/qwen3-customvoice-openvino   voces predefinidas (serena, ryan…)
  engine/runtime/models/qwen3-base-openvino          clonación con muestra y transcripción

Solo necesita openvino-genai, numpy y soundfile. Imprime LQTAC_BACKEND=OpenVINO · CPU, que VS Voxi
muestra en el panel «Última locución». Mismos argumentos que el script del motor LQTAC_VS.
"""
import argparse
import os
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


def main():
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
    options = {"language": language}
    if clone:
        options["ref_audio"] = ov.Tensor(reference_audio(args.ref_audio))
        options["ref_text"] = args.ref_text.strip()
    else:
        options["speaker"] = args.speaker.strip() or "serena"
        if args.instruct.strip():
            options["instruct"] = args.instruct.strip()
    result = pipe.generate(args.text, **options)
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
