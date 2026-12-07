"""Reglas (con expresiones regulares) para decidir qué copia de un grupo
de duplicados se MANTIENE y cuáles se eliminan.

Las reglas se aplican EN ORDEN y van acotando los candidatos a ser la
copia que se queda; la primera que deja un subconjunto no vacío lo aplica,
y las siguientes desempatan. Al final queda una copia que se mantiene y
el resto se marca para eliminar. Además:

* ``proteger_regex``: las rutas que casen NUNCA se marcan para eliminar.
* Un grupo siempre conserva al menos una copia (nunca se borra la última).

Tipos de regla (campo ``tipo``; ``patron`` es una regex sobre la ruta
completa o sobre el nombre, sin distinguir mayúsculas):
  preferir_ruta / evitar_ruta        -> sobre la ruta completa
  preferir_nombre / evitar_nombre    -> sobre el nombre de fichero
  mas_antiguo / mas_reciente         -> por fecha de modificación
  nombre_mas_corto / nombre_mas_largo
  ruta_mas_corta / ruta_mas_larga
Formato de texto (una por línea): ``tipo: patron`` o solo ``tipo``.
Líneas que empiezan por # se ignoran.
"""
from __future__ import annotations

import os
import re
from dataclasses import dataclass

TIPOS_REGEX = {"preferir_ruta", "evitar_ruta", "preferir_nombre", "evitar_nombre"}
TIPOS_SIMPLES = {"mas_antiguo", "mas_reciente", "nombre_mas_corto", "nombre_mas_largo",
                 "ruta_mas_corta", "ruta_mas_larga"}


class ReglaInvalida(ValueError):
    pass


@dataclass(frozen=True)
class Regla:
    tipo: str
    patron: str = ""


def parsear_reglas(texto: str) -> list[Regla]:
    """Texto -> reglas. Lanza ReglaInvalida con la línea y el motivo."""
    reglas = []
    for n, linea in enumerate((texto or "").splitlines(), start=1):
        linea = linea.strip()
        if not linea or linea.startswith("#"):
            continue
        tipo, _, patron = linea.partition(":")
        tipo, patron = tipo.strip().lower(), patron.strip()
        if tipo in TIPOS_REGEX:
            if not patron:
                raise ReglaInvalida(f"Línea {n}: '{tipo}' necesita una expresión regular")
            try:
                re.compile(patron, re.IGNORECASE)
            except re.error as exc:
                raise ReglaInvalida(f"Línea {n}: regex inválida ({exc})") from exc
        elif tipo not in TIPOS_SIMPLES:
            raise ReglaInvalida(f"Línea {n}: tipo de regla desconocido '{tipo}'")
        reglas.append(Regla(tipo, patron))
    return reglas


def validar_regex(patron: str) -> str | None:
    """None si es válida; si no, el mensaje de error."""
    if not patron:
        return None
    try:
        re.compile(patron, re.IGNORECASE)
        return None
    except re.error as exc:
        return str(exc)


def _mtime(ruta: str) -> float:
    try:
        return os.stat(ruta).st_mtime
    except OSError:
        return float("inf")


def _acotar(cands: list[str], regla: Regla) -> list[str]:
    t = regla.tipo
    if t in TIPOS_REGEX:
        rx = re.compile(regla.patron, re.IGNORECASE)
        campo = (lambda p: p) if t.endswith("ruta") else os.path.basename
        coinciden = [p for p in cands if rx.search(campo(p))]
        if t.startswith("preferir"):
            return coinciden or cands
        resto = [p for p in cands if p not in coinciden]
        return resto or cands
    claves = {
        "mas_antiguo": lambda p: _mtime(p),
        "mas_reciente": lambda p: -_mtime(p),
        "nombre_mas_corto": lambda p: len(os.path.basename(p)),
        "nombre_mas_largo": lambda p: -len(os.path.basename(p)),
        "ruta_mas_corta": lambda p: len(p),
        "ruta_mas_larga": lambda p: -len(p),
    }
    k = claves[t]
    mejor = min(k(p) for p in cands)
    return [p for p in cands if k(p) == mejor]


def decidir_grupo(rutas: list[str], reglas: list[Regla],
                  proteger_regex: str = "") -> dict[str, str]:
    """Devuelve {ruta: 'MANTENER' | 'ELIMINAR'}. Siempre queda al menos
    una copia en MANTENER. Determinista: desempata por orden alfabético."""
    if not rutas:
        return {}
    cands = sorted(rutas)
    for r in reglas:
        cands = _acotar(cands, r)
    keeper = cands[0]
    rx_prot = re.compile(proteger_regex, re.IGNORECASE) if proteger_regex else None
    out = {}
    for p in rutas:
        protegida = bool(rx_prot and rx_prot.search(p))
        out[p] = "MANTENER" if (p == keeper or protegida) else "ELIMINAR"
    return out
