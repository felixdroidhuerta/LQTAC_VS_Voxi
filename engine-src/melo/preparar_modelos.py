"""Descarga los modelos de MeloTTS y OpenVoice V2 (modelos.json) en runtime\\ del motor.

    python preparar_modelos.py <carpeta runtime>

Cada archivo se baja de una revisión fija de Hugging Face y se comprueba su tamaño y, si es un modelo,
su SHA-256. La caché se escribe con archivos reales (sin blobs ni enlaces) y con refs/main apuntando a esa
revisión, para que MeloTTS la encuentre sin conexión. Solo usa la biblioteca estándar.
"""

from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
from pathlib import Path
import sys
import time
import urllib.request


def download(url, target, size, sha256):
    if target.exists() and target.stat().st_size == size:
        return
    target.parent.mkdir(parents=True, exist_ok=True)
    partial = target.with_name(target.name + ".part")
    for attempt in range(4):
        try:
            digest = hashlib.sha256()
            with urllib.request.urlopen(url, timeout=120) as response, open(partial, "wb") as out:
                while chunk := response.read(1 << 20):
                    digest.update(chunk)
                    out.write(chunk)
            if partial.stat().st_size != size:
                raise OSError(f"tamaño {partial.stat().st_size}, se esperaba {size}")
            if sha256 and digest.hexdigest() != sha256:
                raise OSError("el SHA-256 no coincide")
            partial.replace(target)
            return
        except OSError as error:
            if attempt == 3:
                raise RuntimeError(f"No se pudo descargar {url}: {error}") from error
            time.sleep(5 * 2**attempt)


def main():
    if len(sys.argv) != 2:
        raise SystemExit("Uso: python preparar_modelos.py <carpeta runtime>")
    runtime = Path(sys.argv[1])
    models = json.loads(Path(__file__).with_name("modelos.json").read_text(encoding="utf-8"))["models"]
    jobs = []
    for model in models:
        repo, revision = model["repo"], model["revision"]
        if "target" in model:
            folder = runtime / model["target"]
        else:
            cache = runtime / "hf_cache" / "hub" / ("models--" + repo.replace("/", "--"))
            (cache / "refs").mkdir(parents=True, exist_ok=True)
            (cache / "refs" / "main").write_text(revision, encoding="ascii")
            folder = cache / "snapshots" / revision
        for file in model["files"]:
            url = f"https://huggingface.co/{repo}/resolve/{revision}/{file['name']}"
            jobs.append((url, folder / file["name"], file["size"], file.get("sha256")))
    with ThreadPoolExecutor(4) as pool:
        for future in [pool.submit(download, *job) for job in jobs]:
            future.result()

    lines = ["Modelos incluidos en el componente MeloTTS y OpenVoice V2 de VS Voxi, sin modificar.", ""]
    for model in models:
        lines += [f"{model['repo']}", f"  Licencia: {model['license']}", f"  Origen: https://huggingface.co/{model['repo']}/tree/{model['revision']}"]
        if "notice" in model:
            lines.append(f"  Nota: {model['notice']}")
        lines.append("")
    licenses = runtime / "openvoice" / "licenses"
    licenses.mkdir(parents=True, exist_ok=True)
    (licenses / "MODELOS.txt").write_text("\n".join(lines), encoding="utf-8")
    print(f"Modelos listos: {len(jobs)} archivos, {sum(job[2] for job in jobs) / 1e9:.1f} GB")


if __name__ == "__main__":
    main()
