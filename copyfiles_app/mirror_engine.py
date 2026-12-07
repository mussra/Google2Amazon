"""Copia en espejo: deja cada destino igual que el origen.

* Copia lo nuevo y actualiza lo distinto (por tamaño+fecha, o por contenido).
* Lo que sobra en el destino SOLO se elimina si ``borrar_sobrantes`` está
  activo (apagado por defecto), y por defecto se mueve a una carpeta de
  cuarentena dentro del destino (reversible), no se borra.
* Varios destinos (cada uno se refleja por separado), verificación tras copiar.
* Siempre se puede pedir primero el plan (``planificar``) sin tocar nada.
* Seguridad: se niega a borrar si el origen parece vacío o ilegible, y si
  destino y origen se contienen entre sí.
* Los ficheros excluidos por máscara no se copian NI se borran del destino.
"""
from __future__ import annotations

import hashlib
import logging
import os
import shutil
import time
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable

from .filters import MaskFilter

logger = logging.getLogger(__name__)

CUARENTENA = "_espejo_borrados"
LogCallback = Callable[[str, str], None]


@dataclass
class Accion:
    tipo: str          # "copiar" | "actualizar" | "borrar"
    destino_raiz: str
    rel: str
    tamano: int = 0


@dataclass
class Plan:
    acciones: list[Accion] = field(default_factory=list)
    iguales: int = 0
    errores: list[str] = field(default_factory=list)

    def cuenta(self, tipo: str) -> int:
        return sum(1 for a in self.acciones if a.tipo == tipo)


def _sha256(p: Path) -> str:
    h = hashlib.sha256()
    with open(p, "rb") as f:
        while c := f.read(1024 * 1024):
            h.update(c)
    return h.hexdigest()


class MirrorEngine:
    def __init__(self, origen: str, destinos: list[str], on_log: LogCallback,
                 comparar: str = "tamano_fecha", borrar_sobrantes: bool = False,
                 modo_borrado: str = "cuarentena", verificar: str = "hash",
                 mascara_incluir: str = "", mascara_excluir: str = "",
                 permitir_origen_vacio: bool = False, tolerancia_mtime: float = 2.0):
        self.origen = Path(origen).resolve()
        self.destinos = [Path(d).resolve() for d in destinos if str(d).strip()]
        self.on_log = on_log
        self.comparar = comparar
        self.borrar_sobrantes = borrar_sobrantes
        self.modo_borrado = modo_borrado
        self.verificar = verificar
        self.mascara = MaskFilter(mascara_incluir, mascara_excluir)
        self.permitir_origen_vacio = permitir_origen_vacio
        self.tol = tolerancia_mtime
        self.activo = False

    # ------------------------------------------------------------------
    def validar(self) -> str | None:
        if not self.origen.is_dir():
            return f"El origen no existe o no es una carpeta: {self.origen}"
        if not self.destinos:
            return "No hay carpeta destino."
        if len(set(self.destinos)) != len(self.destinos):
            return "Hay destinos repetidos."
        for d in self.destinos:
            if d == self.origen or self.origen in d.parents or d in self.origen.parents:
                return f"El destino {d} y el origen no pueden contenerse entre sí."
            if d.parent == d:
                return f"El destino {d} es la raíz de una unidad: elige una carpeta."
        return None

    def _listar(self, raiz: Path, ignorar_cuarentena: bool) -> dict[str, os.stat_result]:
        out: dict[str, os.stat_result] = {}
        for dirpath, dirnames, ficheros in os.walk(raiz):
            if ignorar_cuarentena:
                dirnames[:] = [d for d in dirnames if d != CUARENTENA]
            for n in ficheros:
                if not self.mascara.acepta(n):
                    continue
                p = Path(dirpath) / n
                try:
                    out[p.relative_to(raiz).as_posix()] = p.stat()
                except OSError as exc:
                    logger.debug("No se pudo leer %s: %s", p, exc)
        return out

    def _distinto(self, rel: str, so: os.stat_result, sd: os.stat_result, d: Path) -> bool:
        if so.st_size != sd.st_size:
            return True
        if self.comparar == "contenido":
            return _sha256(self.origen / rel) != _sha256(d / rel)
        return abs(so.st_mtime - sd.st_mtime) > self.tol

    def planificar(self) -> Plan:
        plan = Plan()
        err = self.validar()
        if err:
            plan.errores.append(err)
            return plan
        src = self._listar(self.origen, False)
        if not src and self.borrar_sobrantes and not self.permitir_origen_vacio:
            plan.errores.append("El origen no tiene ficheros: no se planifica borrar nada del destino "
                                "(protección contra vaciar el destino por error).")
            return plan
        for d in self.destinos:
            dst = self._listar(d, True) if d.exists() else {}
            for rel, so in src.items():
                sd = dst.get(rel)
                if sd is None:
                    plan.acciones.append(Accion("copiar", str(d), rel, so.st_size))
                elif self._distinto(rel, so, sd, d):
                    plan.acciones.append(Accion("actualizar", str(d), rel, so.st_size))
                else:
                    plan.iguales += 1
            if self.borrar_sobrantes:
                for rel, sd in dst.items():
                    if rel not in src:
                        plan.acciones.append(Accion("borrar", str(d), rel, sd.st_size))
        return plan

    # ------------------------------------------------------------------
    def _copiar(self, rel: str, destino_raiz: Path) -> None:
        o, d = self.origen / rel, destino_raiz / rel
        d.parent.mkdir(parents=True, exist_ok=True)
        tmp = d.with_name(d.name + ".part")
        try:
            shutil.copy2(o, tmp)
            if o.stat().st_size != tmp.stat().st_size:
                raise OSError("tamaño distinto tras copiar")
            if self.verificar == "hash" and _sha256(o) != _sha256(tmp):
                raise OSError("SHA-256 distinto tras copiar")
            os.replace(tmp, d)
        finally:
            if tmp.exists():
                try:
                    tmp.unlink()
                except OSError:
                    pass

    def _quitar(self, rel: str, destino_raiz: Path, sello: str) -> None:
        d = destino_raiz / rel
        if self.modo_borrado == "permanente":
            d.unlink()
        elif self.modo_borrado == "papelera":
            from send2trash import send2trash
            send2trash(str(d))
        else:
            q = destino_raiz / CUARENTENA / sello / rel
            q.parent.mkdir(parents=True, exist_ok=True)
            shutil.move(str(d), str(q))
        # limpiar carpetas vacías que quedan (sin tocar la raíz ni la cuarentena)
        p = d.parent
        while p != destino_raiz and p.exists() and not any(p.iterdir()):
            p.rmdir()
            p = p.parent

    def ejecutar(self, plan: Plan | None = None, dry_run: bool = False) -> dict:
        plan = plan or self.planificar()
        res = {"copiados": 0, "actualizados": 0, "borrados": 0, "errores": len(plan.errores),
               "iguales": plan.iguales}
        for e in plan.errores:
            self.on_log(f"❌ {e}", "error")
        if plan.errores:
            return res
        sello = time.strftime("%Y%m%d_%H%M%S")
        self.activo = True
        # primero copiar/actualizar, después borrar (si algo falla, no se pierde nada)
        orden = sorted(plan.acciones, key=lambda a: a.tipo == "borrar")
        for a in orden:
            if not self.activo:
                break
            raiz = Path(a.destino_raiz)
            if a.tipo == "borrar" and res["errores"] and not dry_run:
                self.on_log("⏭️ Se omiten los borrados: hubo errores al copiar (no se elimina nada "
                            "del destino hasta que el espejo se complete sin fallos).", "error")
                break
            try:
                if dry_run:
                    self.on_log(f"[simulación] {a.tipo}: {a.rel} -> {raiz}", "info")
                    continue
                if a.tipo == "borrar":
                    self._quitar(a.rel, raiz, sello)
                    res["borrados"] += 1
                else:
                    self._copiar(a.rel, raiz)
                    res["copiados" if a.tipo == "copiar" else "actualizados"] += 1
                self.on_log(f"✅ {a.tipo}: {a.rel} -> {raiz}", "ok")
            except (OSError, ImportError) as exc:
                res["errores"] += 1
                self.on_log(f"❌ {a.tipo} {a.rel}: {exc}", "error")
        self.activo = False
        return res

    def detener(self) -> None:
        self.activo = False
