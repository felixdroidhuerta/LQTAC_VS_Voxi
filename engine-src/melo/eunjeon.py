"""Sustituto mínimo de `eunjeon` para g2pkk (coreano de MeloTTS).

En Windows, g2pkk exige `eunjeon` y, si falta, lo instala con pip al generar la primera voz. Ese paquete no
tiene versión para Python 3.11, así que se ofrece la misma interfaz con python-mecab-ko, que es la que
g2pkk usa en los demás sistemas.
"""

from mecab import MeCab as Mecab

__all__ = ["Mecab"]
