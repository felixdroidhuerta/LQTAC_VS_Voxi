"""Puente CLI para generar WAV con MeloTTS en un entorno aislado."""

import argparse
import ctypes
import os
from pathlib import Path
import sys


LANGUAGE_CODES = {
    "Auto": "ES",
    "Español": "ES",
    "English": "EN",
    "Français": "FR",
    "中文": "ZH",
    "日本語": "JP",
    "한국어": "KR",
}


def _use_windows_short_paths():
    """Evita un fallo de pycrfsuite con rutas Windows que contienen caracteres Unicode.

    El perfil de Windows de LQTAC puede tener un espacio no separable en el nombre
    de usuario. La extensión nativa de CRFSuite usada por MeloTTS no abre bien esas
    rutas, pero sí sus equivalentes 8.3 (por ejemplo FELIXH~1).
    """
    if os.name != "nt":
        return

    kernel32 = ctypes.windll.kernel32
    for index, entry in enumerate(list(sys.path)):
        if not entry:
            continue
        try:
            source = os.path.abspath(entry)
            if not os.path.exists(source):
                continue
            required = kernel32.GetShortPathNameW(source, None, 0)
            if not required:
                continue
            buffer = ctypes.create_unicode_buffer(required)
            if kernel32.GetShortPathNameW(source, buffer, required):
                sys.path[index] = buffer.value
        except Exception:
            pass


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
    parser = argparse.ArgumentParser(description="Genera audio local con MeloTTS.")
    parser.add_argument("--text", required=True)
    parser.add_argument("--output", required=True)
    parser.add_argument("--language", default="ES")
    parser.add_argument("--speaker", default="")
    parser.add_argument("--speed", type=float, default=1.0)
    args = parser.parse_args()

    text = args.text.strip()
    if not text:
        raise ValueError("Falta texto")

    nltk_data_dir = Path(__file__).resolve().parents[1] / "runtime" / ".nltk_data"
    nltk_data_dir.mkdir(parents=True, exist_ok=True)
    os.environ["NLTK_DATA"] = str(nltk_data_dir)
    _use_windows_short_paths()
    _use_bundled_models()
    _open_crf_models_in_memory()
    from melo.api import TTS

    language = LANGUAGE_CODES.get(args.language, args.language).upper()
    model = TTS(language=language, device="cpu")
    # spk2id no se puede recorrer directamente: sus voces se leen con keys().
    speaker_ids = model.hps.data.spk2id
    speakers = list(speaker_ids.keys())
    if not speakers:
        raise RuntimeError(f"MeloTTS no devolvió voces para {language}")

    # La voz puede ser la de otro idioma o solo «EN»: entonces se usa la primera del idioma elegido.
    speaker = args.speaker.strip()
    if speaker not in speakers:
        speaker = speakers[0]

    output = Path(args.output)
    output.parent.mkdir(parents=True, exist_ok=True)
    model.tts_to_file(
        text,
        speaker_ids[speaker],
        str(output),
        speed=max(0.5, min(2.0, float(args.speed))),
        quiet=True,
    )

    if not output.exists() or output.stat().st_size == 0:
        raise RuntimeError("MeloTTS no devolvió audio")


if __name__ == "__main__":
    main()
