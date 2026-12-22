"""Puente CLI para clonar una voz con OpenVoice V2 + MeloTTS.

OpenVoice V2 convierte una voz base generada por MeloTTS al color de la voz
de referencia. Se mantiene en el mismo entorno aislado de MeloTTS para evitar
duplicar PyTorch y el diccionario UniDic.
"""

import argparse
import ctypes
import os
from pathlib import Path
import sys


LANGUAGE_CODES = {
    "es": "ES",
    "es-es": "ES",
    "spanish": "ES",
    "español": "ES",
    "en": "EN",
    "english": "EN",
    "fr": "FR",
    "french": "FR",
    "français": "FR",
    "zh": "ZH",
    "chinese": "ZH",
    "中文": "ZH",
    "ja": "JP",
    "japanese": "JP",
    "日本語": "JP",
    "ko": "KR",
    "korean": "KR",
    "한국어": "KR",
}

# Son los embeddings de los hablantes base que vienen en checkpoints_v2.
SOURCE_SE_FILES = {
    "ES": "es.pth",
    "EN": "en-default.pth",
    "FR": "fr.pth",
    "ZH": "zh.pth",
    "JP": "jp.pth",
    "KR": "kr.pth",
}


def _short_path(value):
    """Devuelve una ruta 8.3 cuando Windows la necesita para extensiones nativas."""
    value = str(value)
    if os.name != "nt":
        return value
    try:
        kernel32 = ctypes.windll.kernel32
        source = os.path.abspath(value)
        required = kernel32.GetShortPathNameW(source, None, 0)
        if required:
            buffer = ctypes.create_unicode_buffer(required)
            if kernel32.GetShortPathNameW(source, buffer, required):
                return buffer.value
    except Exception:
        pass
    return value


def _use_windows_short_paths():
    """Evita problemas de extensiones nativas con el nombre Unicode del perfil."""
    if os.name != "nt":
        return
    for index, entry in enumerate(list(sys.path)):
        if entry:
            sys.path[index] = _short_path(entry)


def _torch_load(torch, path, device):
    try:
        return torch.load(path, map_location=device, weights_only=False)
    except TypeError:
        return torch.load(path, map_location=device)


def _use_bundled_models():
    """Con los modelos dentro del componente no hace falta consultar Hugging Face."""
    home = os.environ.get("HF_HOME")
    if home and (Path(home) / "hub" / "models--myshell-ai--MeloTTS-Spanish").is_dir():
        os.environ["HF_HUB_OFFLINE"] = "1"
        os.environ["TRANSFORMERS_OFFLINE"] = "1"


def _open_crf_models_in_memory():
    """Abre los modelos de CRFSuite desde memoria: su lector no admite rutas con tildes.

    Las rutas 8.3 no bastan, porque Windows puede tenerlas desactivadas en el disco.
    """
    import pycrfsuite

    class Tagger(pycrfsuite.Tagger):
        def open(self, name):
            # CRFSuite no copia los datos: hay que conservarlos mientras se use el modelo.
            self._model = Path(name).read_bytes()
            return self.open_inmemory(self._model)

    pycrfsuite.Tagger = Tagger


def main():
    parser = argparse.ArgumentParser(description="Clona una voz con OpenVoice V2.")
    parser.add_argument("--text", required=True)
    parser.add_argument("--output", required=True)
    parser.add_argument("--language", default="es")
    parser.add_argument("--ref-audio", required=True)
    parser.add_argument("--checkpoints", required=True)
    parser.add_argument("--speed", type=float, default=1.0)
    args = parser.parse_args()

    text = args.text.strip()
    if not text:
        raise ValueError("Falta texto")
    reference = Path(args.ref_audio)
    if not reference.exists():
        raise FileNotFoundError(f"No existe el WAV de referencia: {reference}")

    # NLTK 3.9 aplica una validacion estricta de rutas y puede rechazar el
    # directorio Roaming del perfil de Windows. Guardamos sus recursos dentro
    # de la instalacion portable de LQTAC.
    nltk_data_dir = Path(__file__).resolve().parents[1] / "runtime" / ".nltk_data"
    nltk_data_dir.mkdir(parents=True, exist_ok=True)
    os.environ["NLTK_DATA"] = str(nltk_data_dir)
    _use_windows_short_paths()
    _use_bundled_models()
    _open_crf_models_in_memory()
    import torch
    from melo.api import TTS
    from openvoice.api import ToneColorConverter

    language = LANGUAGE_CODES.get(args.language.strip().lower(), args.language.strip().upper())
    if language not in SOURCE_SE_FILES:
        raise ValueError("Idioma no soportado por OpenVoice V2: " + args.language)

    checkpoints = Path(args.checkpoints)
    converter_dir = checkpoints / "converter"
    ses_dir = checkpoints / "base_speakers" / "ses"
    config_path = converter_dir / "config.json"
    checkpoint_path = converter_dir / "checkpoint.pth"
    source_se_path = ses_dir / SOURCE_SE_FILES[language]
    for required in (config_path, checkpoint_path, source_se_path):
        if not required.exists():
            raise FileNotFoundError(f"Falta checkpoint de OpenVoice V2: {required}")

    device = "cuda:0" if torch.cuda.is_available() else "cpu"
    converter = ToneColorConverter(_short_path(config_path), device=device)
    converter.load_ckpt(_short_path(checkpoint_path))

    # MeloTTS aporta la pronunciación y el idioma; OpenVoice aporta el color vocal.
    melo = TTS(language=language, device=device)
    speaker_ids = melo.hps.data.spk2id
    if not speaker_ids:
        raise RuntimeError(f"MeloTTS no devolvió voces para {language}")
    speaker_names = list(speaker_ids.keys()) if hasattr(speaker_ids, "keys") else list(speaker_ids)
    preferred_speaker = language if language in speaker_names else None
    speaker = preferred_speaker or speaker_names[0]

    output = Path(args.output)
    output.parent.mkdir(parents=True, exist_ok=True)
    source_path = output.with_name(output.stem + "_openvoice_source.wav")
    melo.tts_to_file(
        text,
        speaker_ids[speaker],
        _short_path(source_path),
        speed=max(0.5, min(2.0, float(args.speed))),
        quiet=True,
    )

    source_se = _torch_load(torch, _short_path(source_se_path), device)
    if hasattr(source_se, "to"):
        source_se = source_se.to(device)
    target_se = converter.extract_se(_short_path(reference))
    converter.convert(
        audio_src_path=_short_path(source_path),
        src_se=source_se,
        tgt_se=target_se,
        output_path=_short_path(output),
        message="@LQTAC",
    )

    try:
        source_path.unlink()
    except OSError:
        pass
    if not output.exists() or output.stat().st_size == 0:
        raise RuntimeError("OpenVoice V2 no devolvió audio")


if __name__ == "__main__":
    main()
