"""Máscaras de nombre (globs) de inclusión y exclusión, compartidas por la
copia, el espejo y los duplicados. Varias máscaras se separan con ';' o
salto de línea. No distingue mayúsculas. Ej.: ``*.jpg;IMG_*``."""
from __future__ import annotations

import fnmatch
import re


def parse_mascaras(texto: str) -> list[str]:
    return [m.strip().lower() for m in re.split(r"[;\n]", texto or "") if m.strip()]


class MaskFilter:
    def __init__(self, incluir: str = "", excluir: str = ""):
        self.incluir = parse_mascaras(incluir)
        self.excluir = parse_mascaras(excluir)

    def acepta(self, nombre: str) -> bool:
        n = nombre.lower()
        if self.excluir and any(fnmatch.fnmatchcase(n, m) for m in self.excluir):
            return False
        if self.incluir:
            return any(fnmatch.fnmatchcase(n, m) for m in self.incluir)
        return True
