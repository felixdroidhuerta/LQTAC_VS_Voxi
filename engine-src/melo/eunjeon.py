"""Sustituto mínimo de `eunjeon` para g2pkk (coreano de MeloTTS).

En Windows, g2pkk exige `eunjeon` y, si falta, lo instala con pip al generar la primera voz. Ese paquete no
tiene versión para Python 3.11, así que se ofrece la misma interfaz con python-mecab-ko, que es la que
g2pkk usa en los demás sistemas.

python-mecab-ko (`mecab`) va en su propia carpeta: en site-packages, Windows la mezclaría con la de
mecab-python3 (`MeCab`, para el japonés), porque no distingue mayúsculas.
"""

from pathlib import Path
import sys

sys.path.append(str(Path(__file__).with_name("mecab_ko_vendor")))

from mecab import MeCab as Mecab  # noqa: E402

__all__ = ["Mecab"]
