"""lqtac-faster-whisper: transcribe un WAV con faster-whisper en CPU (int8) y guarda un SRT.

    lqtac-faster-whisper --model <carpeta> --input <wav 16 kHz mono> --output <srt> [--language auto] [--threads 8]

VS Voxi convierte antes el audio con FFmpeg, así que aquí se lee el WAV directamente y no se empaqueta PyAV.
"""

import argparse
import os
import sys
import types
import wave


def srt_time(seconds):
    total = max(0, round(seconds * 1000))
    return f"{total // 3600000:02}:{total // 60000 % 60:02}:{total // 1000 % 60:02},{total % 1000:03}"


def read_wav(path):
    import numpy as np

    with wave.open(path, "rb") as audio:
        if (audio.getframerate(), audio.getnchannels(), audio.getsampwidth()) != (16000, 1, 2):
            raise ValueError("El audio debe ser un WAV PCM de 16 bits, mono y a 16 kHz.")
        data = audio.readframes(audio.getnframes())
    return np.frombuffer(data, dtype="<i2").astype("float32") / 32768.0


def main():
    parser = argparse.ArgumentParser(prog="lqtac-faster-whisper")
    parser.add_argument("--model", required=True)
    parser.add_argument("--input", required=True)
    parser.add_argument("--output", required=True)
    parser.add_argument("--language", default="auto")
    parser.add_argument("--threads", type=int, default=8)
    args = parser.parse_args()

    os.environ["HF_HUB_OFFLINE"] = "1"
    # faster-whisper importa PyAV al cargar, pero solo lo usa para decodificar archivos.
    sys.modules["av"] = types.ModuleType("av")
    from faster_whisper import WhisperModel

    threads = max(1, min(args.threads, os.cpu_count() or 1))
    model = WhisperModel(args.model, device="cpu", compute_type="int8", cpu_threads=threads, local_files_only=True)
    language = None if args.language == "auto" else args.language
    segments, _ = model.transcribe(read_wav(args.input), language=language)
    with open(args.output, "w", encoding="utf-8", newline="\n") as srt:
        number = 0
        for segment in segments:
            text = segment.text.strip()
            if text:
                number += 1
                srt.write(f"{number}\n{srt_time(segment.start)} --> {srt_time(segment.end)}\n{text}\n\n")


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        print(f"Error: {error}", file=sys.stderr)
        sys.exit(1)
