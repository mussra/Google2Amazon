"""
Motor de sincronización: escanea un directorio origen, aplica filtros
y copia/mueve los archivos al destino aplicando un patrón de
renombrado dinámico, con checkpoint para poder reanudar tras un corte.
"""
from __future__ import annotations

import getpass
import json
import logging
import os
import re
import shutil
import socket
import time
import threading
from datetime import datetime
from pathlib import Path
from typing import Callable

from .constants import CHK_SINCRO, DICCIONARIO_EXTENSIONES
from .filters import MaskFilter
from .models import AppConfig
from .persistence import HistoryManager

logger = logging.getLogger(__name__)

LogCallback = Callable[[str, str], None]
ProgressCallback = Callable[[int], None]

# Caracteres no válidos en nombres de archivo en la mayoría de sistemas operativos
_INVALID_NAME_CHARS_RE = re.compile(r'[\\*?:"<>|]')


def _sha256(ruta: Path) -> str:
    import hashlib
    h = hashlib.sha256()
    with open(ruta, "rb") as f:
        while chunk := f.read(1024 * 1024):
            h.update(chunk)
    return h.hexdigest()


class SyncEngine:
    """Motor de sincronización de archivos entre carpeta origen y destino."""

    def __init__(self, config: AppConfig, on_log: LogCallback,
                 on_progress: ProgressCallback, history: HistoryManager | None = None,
                 checkpoint_path: Path = CHK_SINCRO):
        self.cfg = config
        self.origen = Path(config.origen).resolve()
        self.destino = Path(config.destino).resolve()
        self.on_log = on_log
        self.on_progress = on_progress
        self.history = history or HistoryManager()
        self.checkpoint_path = checkpoint_path
        self.mascara = MaskFilter(config.mascara_incluir, config.mascara_excluir)
        self.destinos_extra = [Path(l.strip()).resolve()
                               for l in (config.destinos_extra or "").splitlines() if l.strip()]

        self.activo = False
        self._completados: set[str] = set()
        self._seq_lock = threading.Lock()
        self._seq_cache: dict[tuple[str, str, str], int] = {}
        self._cargar_checkpoint()

    # ------------------------------------------------------------------
    # Checkpoint
    # ------------------------------------------------------------------
    def _cargar_checkpoint(self) -> None:
        if not self.checkpoint_path.exists():
            return
        try:
            with open(self.checkpoint_path, "r", encoding="utf-8") as f:
                data = json.load(f)
            if data.get("origen") == str(self.origen) and data.get("destino") == str(self.destino):
                self._completados = set(data.get("completados", []))
        except (OSError, json.JSONDecodeError) as exc:
            logger.warning("Checkpoint de sincronización ilegible, se ignora: %s", exc)

    def _registrar_checkpoint(self, ruta_str: str) -> None:
        self._completados.add(ruta_str)
        try:
            with open(self.checkpoint_path, "w", encoding="utf-8") as f:
                json.dump(
                    {
                        "origen": str(self.origen),
                        "destino": str(self.destino),
                        "completados": list(self._completados),
                    },
                    f,
                )
        except OSError as exc:
            logger.warning("No se pudo guardar el checkpoint de sincronización: %s", exc)

    def limpiar_checkpoint(self) -> None:
        try:
            if self.checkpoint_path.exists():
                self.checkpoint_path.unlink()
        except OSError as exc:
            logger.warning("No se pudo eliminar el checkpoint: %s", exc)

    # ------------------------------------------------------------------
    # Filtros
    # ------------------------------------------------------------------
    def _pasa_filtros(self, archivo: Path) -> bool:
        if not self.mascara.acepta(archivo.name):
            return False
        if self.cfg.regex_excluir:
            try:
                if re.search(self.cfg.regex_excluir, archivo.name):
                    return False
            except re.error as exc:
                logger.debug("RegEx de exclusión inválida (%s): %s", self.cfg.regex_excluir, exc)

        try:
            tamano_mb = archivo.stat().st_size / (1024 * 1024)
            min_mb, max_mb = self.cfg.size_filter_mb()
            if min_mb is not None and tamano_mb < min_mb:
                return False
            if max_mb is not None and tamano_mb > max_mb:
                return False
        except OSError as exc:
            logger.debug("No se pudo leer tamaño de %s: %s", archivo, exc)

        ext = archivo.suffix.lower()
        if ext in DICCIONARIO_EXTENSIONES["fotos"]:
            return self.cfg.chk_fotos
        if ext in DICCIONARIO_EXTENSIONES["videos"]:
            return self.cfg.chk_videos
        if ext in DICCIONARIO_EXTENSIONES["documentos"]:
            return self.cfg.chk_docs
        return self.cfg.chk_otros

    # ------------------------------------------------------------------
    # Resolución de nombres dinámicos
    # ------------------------------------------------------------------
    @staticmethod
    def resolver_nombre_dinamico(patron: str, archivo_path, secuencial: int,
                                  regex_busca: str = "", regex_reemplaza: str = "") -> str:
        archivo = Path(archivo_path)
        try:
            stat = archivo.stat() if archivo.exists() else None
        except OSError:
            stat = None
        f_mtime = datetime.fromtimestamp(stat.st_mtime) if stat else datetime.now()
        f_actual = datetime.now()

        nombre_base = archivo.stem
        if regex_busca:
            try:
                nombre_base = re.sub(regex_busca, regex_reemplaza, nombre_base)
            except re.error as exc:
                logger.debug("RegEx de renombrado inválida: %s", exc)

        tokens = {
            "{nombre_origen}": nombre_base, "{secuencial}": f"{secuencial:04d}",
            "{fecha_fichero}": f_mtime.strftime("%Y_%m_%d"), "{año}": f_mtime.strftime("%Y"),
            "{mes}": f_mtime.strftime("%m"), "{dia}": f_mtime.strftime("%d"),
            "{fecha_actual}": f_actual.strftime("%Y_%m_%d"), "{directorio}": archivo.parent.name,
            "{usuario}": getpass.getuser(), "{equipo}": socket.gethostname(),
            "{source_name}": nombre_base, "{sequential}": f"{secuencial:04d}",
            "{file_date}": f_mtime.strftime("%Y_%m_%d"), "{year}": f_mtime.strftime("%Y"),
            "{month}": f_mtime.strftime("%m"), "{day}": f_mtime.strftime("%d"),
            "{current_date}": f_actual.strftime("%Y_%m_%d"), "{root_folder}": archivo.parent.name,
        }

        resultado = patron
        for token, valor in tokens.items():
            resultado = resultado.replace(token, str(valor))
        return _INVALID_NAME_CHARS_RE.sub("", resultado).strip()

    def _prefijo_secuencial(self, patron_base: str, archivo_origen: Path) -> str:
        """Parte fija del nombre que precede al contador. Se resuelve el
        patrón con un marcador en lugar del número (antes se resolvía con
        0 y el prefijo nunca coincidía con los ficheros ya copiados, así
        que el contador siempre devolvía 1 y los nombres colisionaban)."""
        patron_fichero = patron_base.split("/")[-1] if "/" in patron_base else patron_base
        marca = "\x00SEQ\x00"
        for token in ("{sequential}", "{secuencial}"):
            patron_fichero = patron_fichero.replace(token, marca)
        resuelto = self.resolver_nombre_dinamico(
            patron_fichero, archivo_origen, 0, self.cfg.ren_regex_busca, self.cfg.ren_regex_reemplaza
        )
        return resuelto.split(marca)[0] if marca in resuelto else resuelto

    def _siguiente_secuencial(self, carpeta_destino: Path, patron_base: str,
                               ext: str, archivo_origen: Path) -> int:
        """Siguiente número de secuencia en la carpeta destino. Se lista
        el disco una sola vez por carpeta/patrón; después el contador
        vive en memoria (antes se relistaba la carpeta por cada fichero).
        Protegido con lock por si se paraleliza la copia."""
        with self._seq_lock:
            if not carpeta_destino.exists():
                return 1
            prefix = self._prefijo_secuencial(patron_base, archivo_origen)
            clave = (str(carpeta_destino), prefix, ext)
            if clave in self._seq_cache:
                return self._seq_cache[clave] + 1

            max_secuencial = 0
            try:
                for archivo in carpeta_destino.iterdir():
                    if archivo.is_file() and archivo.suffix.lower() == ext:
                        if not prefix or archivo.name.startswith(prefix):
                            max_secuencial += 1
            except OSError as exc:
                logger.debug("No se pudo listar %s: %s", carpeta_destino, exc)
            self._seq_cache[clave] = max_secuencial
            return max_secuencial + 1

    def _avanzar_secuencial(self, carpeta_destino: Path, patron_base: str,
                            ext: str, archivo_origen: Path) -> None:
        """Marca como usado un número de secuencia tras una copia real."""
        with self._seq_lock:
            clave = (str(carpeta_destino), self._prefijo_secuencial(patron_base, archivo_origen), ext)
            if clave in self._seq_cache:
                self._seq_cache[clave] += 1

    # ------------------------------------------------------------------
    # Copia
    # ------------------------------------------------------------------
    def _copiar_con_seguridad(self, origen_path: Path, destino_path: Path) -> None:
        if self.cfg.dry_run:
            return
        if self.cfg.copia_atomica:
            destino_tmp = destino_path.with_suffix(destino_path.suffix + ".tmp")
            shutil.copy2(origen_path, destino_tmp)
            os.replace(destino_tmp, destino_path)
        else:
            shutil.copy2(origen_path, destino_path)

    def _identicos(self, a: Path, b: Path, modo: str = "hash") -> bool:
        try:
            if a.stat().st_size != b.stat().st_size:
                return False
            return modo != "hash" or _sha256(a) == _sha256(b)
        except OSError:
            return False

    def _verificar_copia(self, origen: Path, destino: Path) -> None:
        modo = "hash" if self.cfg.verificar_copia == "hash" else "tamano"
        if not self._identicos(origen, destino, modo):
            raise OSError(f"Verificación fallida ({modo}) en {destino}")

    def validar_destinos(self) -> str | None:
        """Mensaje de error si la configuración de destinos es peligrosa."""
        todos = [self.destino] + self.destinos_extra
        if len(set(todos)) != len(todos):
            return "Hay carpetas destino repetidas."
        for d in todos:
            if d == self.origen or self.origen in d.parents or d in self.origen.parents:
                return f"El destino {d} no puede contener ni estar dentro del origen."
        return None

    def _copiar_a_extras(self, archivo: Path, ruta_destino: Path) -> list[Path]:
        """Copia (con verificación) a los destinos adicionales, con la misma
        ruta relativa que en el principal. Lanza OSError si alguno falla."""
        creadas = []
        rel = ruta_destino.relative_to(self.destino)
        for extra in self.destinos_extra:
            destino_x = extra / rel
            destino_x.parent.mkdir(parents=True, exist_ok=True)
            if destino_x.exists():
                if self._identicos(archivo, destino_x, "hash"):
                    creadas.append(destino_x)
                    continue
                n = 1
                while destino_x.exists():
                    destino_x = destino_x.with_name(f"{ruta_destino.stem}_{n}{ruta_destino.suffix}")
                    n += 1
            ultimo: OSError | None = None
            for _ in range(2):
                try:
                    self._copiar_con_seguridad(archivo, destino_x)
                    self._verificar_copia(archivo, destino_x)
                    ultimo = None
                    break
                except OSError as exc:
                    ultimo = exc
            if ultimo:
                try:
                    destino_x.unlink()
                except OSError:
                    pass
                raise OSError(f"Destino adicional {extra}: {ultimo}")
            creadas.append(destino_x)
        return creadas

    # ------------------------------------------------------------------
    # Ciclo de vida
    # ------------------------------------------------------------------
    def iniciar(self) -> None:
        try:
            if self._completados:
                self.on_log(
                    f"🔄 Reanudando sesión activa precargada ({len(self._completados)} procesados históricos)",
                    "info",
                )
            error = self.validar_destinos()
            if error:
                self.on_log(f"❌ {error}", "error")
                return
            self._escanear_origen()
            if self.activo:
                self.limpiar_checkpoint()
        except Exception as exc:  # error inesperado de alto nivel: se reporta y se detiene
            logger.exception("Error crítico en el motor de sincronización")
            self.on_log(f"Critical error: {exc}", "error")
        finally:
            self.activo = False

    def detener(self) -> None:
        self.activo = False

    def _escanear_origen(self) -> None:
        if not self.origen.exists():
            self.on_log(f"❌ La carpeta origen no existe: {self.origen}", "error")
            return
        for raiz, _, archivos in os.walk(self.origen):
            if not self.activo:
                return
            for nombre_archivo in archivos:
                if not self.activo:
                    return
                self._procesar_archivo(Path(raiz) / nombre_archivo)

    def _procesar_archivo(self, ruta_archivo: Path) -> None:
        try:
            archivo = ruta_archivo.resolve()
        except OSError as exc:
            self.on_log(f"❌ ERROR resolviendo ruta {ruta_archivo}: {exc}", "error")
            return

        abs_path_str = str(archivo)
        if abs_path_str in self._completados:
            return
        if not archivo.is_file() or self.destino in archivo.parents or archivo == self.destino:
            return
        if not self._pasa_filtros(archivo):
            return

        try:
            ext = archivo.suffix.lower()
            patron_global = self.cfg.patron_renombrado
            nombre_evaluado = self.resolver_nombre_dinamico(
                patron_global, archivo, 1, self.cfg.ren_regex_busca, self.cfg.ren_regex_reemplaza
            )

            if "/" in nombre_evaluado:
                partes = nombre_evaluado.split("/")
                carpeta_destino = self.destino / "/".join(partes[:-1])
                # El patrón del fichero se toma SIN resolver: antes se usaba el
                # ya resuelto con secuencial=1, así que el contador nunca se
                # aplicaba y todos los ficheros salían como ..._0001.
                patron_solo_archivo = patron_global.split("/")[-1]
            else:
                carpeta_destino = self.destino
                patron_solo_archivo = patron_global

            if not self.cfg.dry_run:
                carpeta_destino.mkdir(parents=True, exist_ok=True)

            num_secuencial = self._siguiente_secuencial(carpeta_destino, patron_global, ext, archivo)
            nuevo_nombre_stem = self.resolver_nombre_dinamico(
                patron_solo_archivo, archivo, num_secuencial,
                self.cfg.ren_regex_busca, self.cfg.ren_regex_reemplaza,
            )

            ruta_destino = carpeta_destino / f"{nuevo_nombre_stem}{ext}"
            ya_copiado = (ruta_destino.exists() and not self.cfg.dry_run
                          and self._identicos(archivo, ruta_destino, "hash"))
            if ruta_destino.exists() and not self.cfg.dry_run and not ya_copiado:
                if self.cfg.colision == "omitir":
                    self.on_log(f"⏭️ OMITIDO: {archivo.name}", "info")
                    self._registrar_checkpoint(abs_path_str)
                    return
                base_ts = int(time.time())
                ruta_destino = carpeta_destino / f"{nuevo_nombre_stem}_{base_ts}{ext}"
                n_extra = 1
                while ruta_destino.exists():  # nunca pisar un fichero existente
                    ruta_destino = carpeta_destino / f"{nuevo_nombre_stem}_{base_ts}_{n_extra}{ext}"
                    n_extra += 1

            if not ya_copiado:  # idéntico ya presente: reintento idempotente
                self._copiar_con_seguridad(archivo, ruta_destino)
            tamano = archivo.stat().st_size
            copias_extra: list[Path] = []
            if not self.cfg.dry_run:
                self._verificar_copia(archivo, ruta_destino)
                self._avanzar_secuencial(carpeta_destino, patron_global, ext, archivo)
                if self.destinos_extra:
                    copias_extra = self._copiar_a_extras(archivo, ruta_destino)

            if self.cfg.modo_mover and not self.cfg.dry_run:
                # Nunca borrar el origen sin comprobar que TODAS las copias son idénticas.
                destinos = [ruta_destino] + copias_extra
                if not all(d.exists() and self._identicos(archivo, d, "hash") for d in destinos):
                    raise OSError("Verificación fallida: el origen NO se borra")
                os.unlink(archivo)

            self._registrar_checkpoint(abs_path_str)
            accion_str = "MOVED" if self.cfg.idioma == "en" else ("MOVIDO" if self.cfg.modo_mover else "COPIADO")

            if not self.cfg.dry_run:
                self.history.append("Sincronización", accion_str, archivo, ruta_destino, tamano)

            self.on_log(f"✅ {accion_str}: {archivo.name} -> {ruta_destino.name}", "ok")
            self.on_progress(tamano)
        except OSError as exc:
            self.on_log(f"❌ ERROR: {archivo.name} -> {exc}", "error")
        except Exception:
            logger.exception("Error inesperado procesando %s", archivo)
            self.on_log(f"❌ ERROR inesperado procesando {archivo.name}", "error")
