"""
Origen Android por ADB.

Sustituye al copiado por MTP del Explorador de Windows (lento e inestable
con miles de ficheros) por ``adb``: listado en una sola llamada, descarga
con el protocolo de sync de adb, verificación de tamaño (y SHA-256
opcional) y reanudación con checkpoint.

Flujo: el móvil se vuelca ("importa") a una carpeta intermedia en el PC,
conservando la estructura y las fechas; después el SyncEngine de siempre
renombra/organiza desde esa carpeta. Nada se borra del móvil salvo que se
active expresamente ``borrar_tras_verificar``.
"""
from __future__ import annotations

import hashlib
import json
import logging
import os
import re
import shlex
import shutil
import subprocess
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import dataclass
from pathlib import Path, PurePosixPath
from typing import Callable

logger = logging.getLogger(__name__)

LogCallback = Callable[[str, str], None]
ProgressCallback = Callable[[int], None]

DEFAULT_ROOT = "/sdcard"
# Rutas del almacenamiento que Android no deja leer o que solo son basura.
_EXCLUDED_PREFIXES = ("/sdcard/Android/data", "/sdcard/Android/obb")
_EXCLUDED_PARTS = {".thumbnails", ".trash", ".Trash"}
_EXCLUDED_NAME_PREFIXES = (".trashed-", ".pending-")


class AdbError(RuntimeError):
    pass


@dataclass(frozen=True)
class AdbDevice:
    serial: str
    state: str
    model: str = ""

    @property
    def ready(self) -> bool:
        return self.state == "device"

    def label(self) -> str:
        extra = f" ({self.model})" if self.model else ""
        return f"{self.serial}{extra} [{self.state}]"


@dataclass(frozen=True)
class RemoteFile:
    path: str
    size: int
    mtime: int


def find_adb() -> str | None:
    """Busca adb.exe: carpeta platform-tools incluida con la app,
    variable ADB_PATH, o el PATH del sistema."""
    exe = "adb.exe" if os.name == "nt" else "adb"
    candidates: list[Path] = []
    base = getattr(sys, "_MEIPASS", None)
    if base:
        candidates.append(Path(base) / "platform-tools" / exe)
    candidates.append(Path(sys.executable).parent / "platform-tools" / exe)
    candidates.append(Path(__file__).resolve().parent.parent / "platform-tools" / exe)
    env = os.environ.get("ADB_PATH")
    if env:
        candidates.insert(0, Path(env))
    for c in candidates:
        if c.is_file():
            return str(c)
    return shutil.which("adb")


def es_ruta_excluida(ruta: str) -> bool:
    if ruta.startswith(_EXCLUDED_PREFIXES):
        return True
    p = PurePosixPath(ruta)
    if any(part in _EXCLUDED_PARTS for part in p.parts):
        return True
    return p.name.startswith(_EXCLUDED_NAME_PREFIXES)


def parse_devices(salida: str) -> list[AdbDevice]:
    devs = []
    for linea in salida.splitlines()[1:]:
        partes = linea.split()
        if len(partes) < 2 or linea.startswith("*"):
            continue
        model = ""
        for p in partes[2:]:
            if p.startswith("model:"):
                model = p[6:].replace("_", " ")
        devs.append(AdbDevice(partes[0], partes[1], model))
    return devs


def parse_stat_lines(salida: str) -> list[RemoteFile]:
    """Líneas ``tamaño|mtime|ruta`` (formato de ``stat -c '%s|%Y|%n'``)."""
    out = []
    for linea in salida.splitlines():
        partes = linea.rstrip("\r").split("|", 2)
        if len(partes) != 3:
            continue
        try:
            out.append(RemoteFile(partes[2], int(partes[0]), int(partes[1])))
        except ValueError:
            continue
    return out


class AdbClient:
    def __init__(self, adb_path: str | None = None, runner=subprocess.run):
        self.adb_path = adb_path or find_adb()
        self._runner = runner

    @property
    def disponible(self) -> bool:
        return bool(self.adb_path)

    def _run(self, args: list[str], serial: str | None = None,
             timeout: float = 120, check: bool = True):
        if not self.adb_path:
            raise AdbError("No se encontró adb. Coloca la carpeta platform-tools junto a la app.")
        cmd = [self.adb_path] + (["-s", serial] if serial else []) + args
        kwargs = {"capture_output": True, "timeout": timeout}
        if os.name == "nt":
            kwargs["creationflags"] = 0x08000000  # CREATE_NO_WINDOW
        try:
            res = self._runner(cmd, **kwargs)
        except subprocess.TimeoutExpired as exc:
            raise AdbError(f"adb no respondió a tiempo: {' '.join(args[:2])}") from exc
        except OSError as exc:
            raise AdbError(f"No se pudo ejecutar adb: {exc}") from exc
        stdout = res.stdout.decode("utf-8", "replace") if isinstance(res.stdout, bytes) else (res.stdout or "")
        stderr = res.stderr.decode("utf-8", "replace") if isinstance(res.stderr, bytes) else (res.stderr or "")
        if check and res.returncode != 0:
            raise AdbError((stderr or stdout).strip() or f"adb falló (código {res.returncode})")
        return res.returncode, stdout, stderr

    # --- dispositivos ---------------------------------------------------
    def devices(self) -> list[AdbDevice]:
        _, out, _ = self._run(["devices", "-l"], timeout=30)
        return parse_devices(out)

    def start_server(self) -> None:
        self._run(["start-server"], timeout=30, check=False)

    def pair(self, hostport: str, code: str) -> str:
        _, out, err = self._run(["pair", hostport, code], timeout=30)
        return (out or err).strip()

    def connect(self, hostport: str) -> str:
        _, out, err = self._run(["connect", hostport], timeout=30)
        texto = (out or err).strip()
        if "connected" not in texto.lower() or "cannot" in texto.lower() or "failed" in texto.lower():
            raise AdbError(texto or "No se pudo conectar por WiFi")
        return texto

    # --- ficheros -------------------------------------------------------
    def list_files(self, serial: str, roots: list[str]) -> list[RemoteFile]:
        vistos: dict[str, RemoteFile] = {}
        for root in roots:
            root = root.strip().rstrip("/") or DEFAULT_ROOT
            cmd = ("find {r} -type f -exec stat -c '%s|%Y|%n' {{}} +"
                   .format(r=shlex.quote(root)))
            # rc != 0 es normal si hay carpetas sin permiso; se aprovecha lo listado.
            _, out, _ = self._run(["shell", cmd], serial, timeout=600, check=False)
            for rf in parse_stat_lines(out):
                if not es_ruta_excluida(rf.path):
                    vistos[rf.path] = rf
        return sorted(vistos.values(), key=lambda f: f.path)

    def remote_sha256(self, serial: str, path: str) -> str:
        _, out, _ = self._run(["shell", f"sha256sum {shlex.quote(path)}"], serial, timeout=1800)
        m = re.match(r"([0-9a-fA-F]{64})", out.strip())
        if not m:
            raise AdbError(f"sha256sum no disponible o falló en el móvil para {path}")
        return m.group(1).lower()

    def pull(self, serial: str, remote: str, local: Path) -> None:
        self._run(["pull", "-a", remote, str(local)], serial, timeout=3600)

    def push(self, serial: str, local: Path, remote: str) -> None:
        self._run(["push", "-a", str(local), remote], serial, timeout=3600)

    def mkdir_remote(self, serial: str, remote_dir: str) -> None:
        self._run(["shell", f"mkdir -p {shlex.quote(remote_dir)}"], serial, timeout=60)

    def move_remote(self, serial: str, origen: str, destino: str) -> None:
        self._run(["shell", f"mv {shlex.quote(origen)} {shlex.quote(destino)}"], serial, timeout=60)

    def remove(self, serial: str, remote: str) -> None:
        self._run(["shell", f"rm -f {shlex.quote(remote)}"], serial, timeout=60)


def staging_raiz_para(destino: str | Path) -> Path:
    """Carpeta de volcado de los móviles: HERMANA del destino (misma unidad,
    pero fuera de él, para que el motor de copia no la confunda con el
    destino). Falla si el destino es la raíz de una unidad."""
    d = Path(destino).resolve()
    if d.parent == d:
        raise AdbError("El destino es la raíz de una unidad: elige una carpeta (p. ej. D:\\Fotos).")
    return d.parent / f"{d.name}_android_staging"


def carpeta_staging(base: Path, serial: str) -> Path:
    """Subcarpeta propia de cada móvil dentro del staging: dos móviles con
    la misma estructura (DCIM/Camera/IMG_0001.jpg) no se pisan."""
    limpio = re.sub(r"[^A-Za-z0-9._-]", "_", serial) or "movil"
    return Path(base) / limpio


def sha256_local(path: Path, bloque: int = 1024 * 1024) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while chunk := f.read(bloque):
            h.update(chunk)
    return h.hexdigest()


class AndroidImporter:
    """Vuelca ficheros del móvil a ``staging`` con verificación y reanudación."""

    def __init__(self, client: AdbClient, serial: str, roots: list[str], staging: Path,
                 on_log: LogCallback, on_progress: ProgressCallback,
                 hilos: int = 3, verificar_hash: bool = True,
                 borrar_tras_verificar: bool = False, checkpoint_path: Path | None = None,
                 reintentos: int = 3, pausa_reintento: float = 2.0):
        self.client = client
        self.serial = serial
        self.roots = [r for r in roots if r.strip()] or [DEFAULT_ROOT]
        self.staging = Path(staging)
        self.on_log = on_log
        self.on_progress = on_progress
        self.hilos = max(1, min(8, int(hilos)))
        self.verificar_hash = verificar_hash
        self.borrar = borrar_tras_verificar
        self.reintentos = reintentos
        self.pausa = pausa_reintento
        self.checkpoint_path = checkpoint_path
        self.activo = False
        self.resumen = {"copiados": 0, "saltados": 0, "errores": 0, "borrados": 0, "bytes": 0}
        self._lock = threading.Lock()
        self._hechos: set[str] = set()
        self._pend_ck = 0
        self._fallos_seguidos = 0
        self._cargar_checkpoint()

    @staticmethod
    def _clave(rf: RemoteFile) -> str:
        return f"{rf.path}|{rf.size}|{rf.mtime}"

    def _cargar_checkpoint(self) -> None:
        p = self.checkpoint_path
        if not p or not p.exists():
            return
        try:
            data = json.loads(p.read_text(encoding="utf-8"))
            if data.get("serial") == self.serial and data.get("staging") == str(self.staging):
                self._hechos = set(data.get("hechos", []))
        except (OSError, json.JSONDecodeError) as exc:
            logger.warning("Checkpoint Android ilegible, se ignora: %s", exc)

    def _guardar_checkpoint(self) -> None:
        if not self.checkpoint_path:
            return
        tmp = self.checkpoint_path.with_suffix(".tmp")
        try:
            tmp.write_text(json.dumps({"serial": self.serial, "staging": str(self.staging),
                                       "hechos": sorted(self._hechos)}), encoding="utf-8")
            os.replace(tmp, self.checkpoint_path)
        except OSError as exc:
            logger.warning("No se pudo guardar el checkpoint Android: %s", exc)

    def limpiar_checkpoint(self) -> None:
        try:
            if self.checkpoint_path and self.checkpoint_path.exists():
                self.checkpoint_path.unlink()
        except OSError:
            pass

    def detener(self) -> None:
        self.activo = False

    def _destino_local(self, rf: RemoteFile) -> Path:
        rel = PurePosixPath(rf.path).relative_to("/") if rf.path.startswith("/") else PurePosixPath(rf.path)
        partes = [p for p in rel.parts if p not in ("", ".", "..")]
        if partes and partes[0] == "sdcard":
            partes = partes[1:]
        return self.staging.joinpath(*partes)

    def _copiar_contando(self, rf: RemoteFile) -> str:
        """Cuenta fallos seguidos dentro del hilo de trabajo: con 10 se
        para todo (móvil desconectado), sin esperar a que acaben todos."""
        try:
            res = self._copiar_uno(rf)
        except AdbError as exc:
            if str(exc) != "Cancelado":
                with self._lock:
                    self._fallos_seguidos += 1
                    parar = self._fallos_seguidos >= 10 and self.activo
                    if parar:
                        self.activo = False
                if parar:
                    self.on_log("⛔ 10 fallos seguidos: ¿móvil desconectado? Se para. "
                                "Vuelve a lanzar para reanudar.", "error")
            raise
        with self._lock:
            self._fallos_seguidos = 0
        return res

    def _copiar_uno(self, rf: RemoteFile) -> str:
        """Devuelve 'copiado' o 'saltado'. Lanza AdbError si no se logra."""
        local = self._destino_local(rf)
        local.parent.mkdir(parents=True, exist_ok=True)
        tmp = local.with_name(local.name + ".part")
        ultimo: Exception | None = None
        for intento in range(1, self.reintentos + 1):
            if not self.activo:
                raise AdbError("Cancelado")
            try:
                if tmp.exists():
                    tmp.unlink()
                self.client.pull(self.serial, rf.path, tmp)
                if tmp.stat().st_size != rf.size:
                    raise AdbError(f"Tamaño distinto tras copiar ({tmp.stat().st_size} != {rf.size})")
                if self.verificar_hash or self.borrar:
                    if self.client.remote_sha256(self.serial, rf.path) != sha256_local(tmp):
                        raise AdbError("El SHA-256 no coincide")
                os.replace(tmp, local)
                try:
                    os.utime(local, (rf.mtime, rf.mtime))
                except OSError:
                    pass
                if self.borrar:
                    self.client.remove(self.serial, rf.path)
                    with self._lock:
                        self.resumen["borrados"] += 1
                return "copiado"
            except (AdbError, OSError) as exc:
                ultimo = exc
                if not self.activo:
                    break
                if tmp.exists():
                    try:
                        tmp.unlink()
                    except OSError:
                        pass
                if intento < self.reintentos:
                    time.sleep(self.pausa * intento)
        raise AdbError(str(ultimo))

    def _marcar_hecho(self, rf: RemoteFile) -> None:
        with self._lock:
            self._hechos.add(self._clave(rf))
            self._pend_ck += 1
            if self._pend_ck >= 25:
                self._pend_ck = 0
                self._guardar_checkpoint()

    def iniciar(self) -> dict:
        self.activo = True
        try:
            self.on_log("📱 Listando ficheros del móvil...", "info")
            ficheros = self.client.list_files(self.serial, self.roots)
            pendientes = [f for f in ficheros if self._clave(f) not in self._hechos]
            self.resumen["saltados"] = len(ficheros) - len(pendientes)
            self.on_log(f"📱 {len(ficheros)} ficheros en el móvil; {len(pendientes)} por copiar "
                        f"({self.resumen['saltados']} ya copiados antes).", "info")
            if not self.activo:
                return self.resumen
            with ThreadPoolExecutor(max_workers=self.hilos) as pool:
                futs = {pool.submit(self._copiar_contando, f): f for f in pendientes}
                for fut in as_completed(futs):
                    rf = futs[fut]
                    try:
                        fut.result()
                        self._marcar_hecho(rf)
                        with self._lock:
                            self.resumen["copiados"] += 1
                            self.resumen["bytes"] += rf.size
                        self.on_log(f"✅ {PurePosixPath(rf.path).name}", "ok")
                        self.on_progress(rf.size)
                    except AdbError as exc:
                        if str(exc) == "Cancelado":
                            continue
                        with self._lock:
                            self.resumen["errores"] += 1
                        self.on_log(f"❌ {rf.path}: {exc}", "error")
            return self.resumen
        except AdbError as exc:
            self.on_log(f"❌ {exc}", "error")
            self.resumen["errores"] += 1
            return self.resumen
        finally:
            with self._lock:
                self._guardar_checkpoint()
            self.activo = False


class AndroidExporter:
    """Envía una carpeta del PC a un móvil (adb push) sin pisar nada:
    lo que ya existe igual se salta, lo que existe distinto se sube con
    otro nombre, y cada fichero se verifica (tamaño y, opcional, SHA-256)."""

    def __init__(self, client: AdbClient, serial: str, local_root: Path, remote_root: str,
                 on_log: LogCallback, verificar_hash: bool = True, reintentos: int = 2):
        self.client = client
        self.serial = serial
        self.local_root = Path(local_root)
        self.remote_root = remote_root.rstrip("/") or "/sdcard"
        self.on_log = on_log
        self.verificar_hash = verificar_hash
        self.reintentos = reintentos
        self.activo = False
        self.resumen = {"enviados": 0, "iguales": 0, "renombrados": 0, "errores": 0}

    def _nombre_libre(self, remoto: str, existentes: set[str]) -> str:
        p = PurePosixPath(remoto)
        n = 1
        while True:
            cand = str(p.with_name(f"{p.stem}_{n}{p.suffix}"))
            if cand not in existentes:
                return cand
            n += 1

    def iniciar(self) -> dict:
        self.activo = True
        try:
            existentes = {f.path: f for f in self.client.list_files(self.serial, [self.remote_root])}
        except AdbError as exc:
            self.on_log(f"❌ {exc}", "error")
            self.resumen["errores"] += 1
            return self.resumen
        for dirpath, _, nombres in os.walk(self.local_root):
            for nombre in sorted(nombres):
                if not self.activo:
                    return self.resumen
                local = Path(dirpath) / nombre
                rel = local.relative_to(self.local_root).as_posix()
                remoto = f"{self.remote_root}/{rel}"
                try:
                    tam = local.stat().st_size
                    ya = existentes.get(remoto)
                    if ya is not None:
                        igual = ya.size == tam and (
                            not self.verificar_hash or
                            self.client.remote_sha256(self.serial, remoto) == sha256_local(local))
                        if igual:
                            self.resumen["iguales"] += 1
                            self.on_log(f"⏭️ ya está igual en el móvil: {rel}", "info")
                            continue
                        remoto = self._nombre_libre(remoto, set(existentes))
                        self.resumen["renombrados"] += 1
                    self._enviar(local, remoto, tam)
                    existentes[remoto] = RemoteFile(remoto, tam, 0)
                    self.resumen["enviados"] += 1
                    self.on_log(f"✅ {rel} -> {remoto}", "ok")
                except (AdbError, OSError) as exc:
                    self.resumen["errores"] += 1
                    self.on_log(f"❌ {rel}: {exc}", "error")
        self.activo = False
        return self.resumen

    def _enviar(self, local: Path, remoto: str, tam: int) -> None:
        tmp = remoto + ".part"
        ultimo: Exception | None = None
        for _ in range(self.reintentos):
            try:
                self.client.mkdir_remote(self.serial, str(PurePosixPath(remoto).parent))
                self.client.push(self.serial, local, tmp)
                stat = self.client.list_files(self.serial, [tmp])
                if not stat or stat[0].size != tam:
                    raise AdbError("Tamaño distinto en el móvil tras enviar")
                if self.verificar_hash and self.client.remote_sha256(self.serial, tmp) != sha256_local(local):
                    raise AdbError("El SHA-256 no coincide en el móvil")
                self.client.move_remote(self.serial, tmp, remoto)
                return
            except AdbError as exc:
                ultimo = exc
                try:
                    self.client.remove(self.serial, tmp)
                except AdbError:
                    pass
        raise AdbError(str(ultimo))

    def detener(self) -> None:
        self.activo = False
