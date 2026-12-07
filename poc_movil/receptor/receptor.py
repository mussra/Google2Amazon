"""Receptor POC: recibe ficheros de un móvil por HTTP en la red local y los
verifica por SHA-256. Solo biblioteca estándar.

Reglas: nunca pisa nada (si existe distinto, guarda con sufijo _N), cada
fichero se escribe en .part y solo se mueve a su sitio si el hash coincide,
las rutas se sanean (sin .. ni absolutas) y todo cuelga de destino/<móvil>/.
NOTA POC: HTTP sin TLS, solo para red doméstica de confianza. La versión
completa debe usar HTTPS con certificado fijado."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path, PurePosixPath
from urllib.parse import parse_qs, urlparse

VERSION = "poc-1"
CHUNK = 1024 * 1024
_NOMBRE_OK = re.compile(r"[^A-Za-z0-9._ -]")


def limpiar_dispositivo(nombre: str) -> str:
    n = _NOMBRE_OK.sub("_", (nombre or "").strip())[:60].strip(". ")
    return n or "movil"


def ruta_segura(rel: str) -> PurePosixPath:
    """Convierte una ruta del móvil en relativa y sin escapes; ValueError si no vale."""
    p = PurePosixPath(rel.replace("\\", "/"))
    partes = [x for x in p.parts if x not in ("", "/")]
    if not partes or any(x in ("..", ".") for x in partes) or p.is_absolute():
        raise ValueError(f"ruta no válida: {rel!r}")
    if any("\x00" in x for x in partes):
        raise ValueError("ruta no válida")
    return PurePosixPath(*partes)


def sha256_fichero(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for b in iter(lambda: f.read(CHUNK), b""):
            h.update(b)
    return h.hexdigest()


class Almacen:
    def __init__(self, destino: Path, token: str):
        self.destino = Path(destino).resolve()
        self.destino.mkdir(parents=True, exist_ok=True)
        self.token = token
        self.salida = None  # callable opcional para avisar en consola
        self.lock = threading.Lock()
        self.estado_path = self.destino / "_receptor_estado.json"
        self.estado: dict = {}
        if self.estado_path.exists():
            try:
                self.estado = json.loads(self.estado_path.read_text("utf-8"))
            except (OSError, ValueError):
                self.estado = {}

    def _guardar_estado(self) -> None:
        tmp = self.estado_path.with_suffix(".tmp")
        tmp.write_text(json.dumps(self.estado, indent=1, ensure_ascii=False), "utf-8")
        os.replace(tmp, self.estado_path)

    def evento(self, dispositivo: str, **campos) -> None:
        with self.lock:
            d = self.estado.setdefault(dispositivo, {"enviados": 0, "iguales": 0, "errores": 0})
            for k, v in campos.items():
                if k in ("enviados", "iguales", "errores"):
                    d[k] += v
                else:
                    d[k] = v
            d["visto"] = time.strftime("%Y-%m-%d %H:%M:%S")
            self._guardar_estado()

    def carpeta(self, dispositivo: str) -> Path:
        c = self.destino / limpiar_dispositivo(dispositivo)
        c.mkdir(parents=True, exist_ok=True)
        return c

    def destino_de(self, dispositivo: str, rel: str) -> Path:
        base = self.carpeta(dispositivo).resolve()
        final = (base / ruta_segura(rel)).resolve()
        if base != final and base not in final.parents:
            raise ValueError("ruta fuera de la carpeta del móvil")
        return final

    def decidir(self, dispositivo: str, rel: str, size: int, sha: str) -> str:
        """'igual' si ya hay un fichero idéntico (en su ruta o en una copia renombrada),
        'subir' en otro caso."""
        final = self.destino_de(dispositivo, rel)
        for cand in self._candidatos(final):
            if cand.is_file() and cand.stat().st_size == size and sha256_fichero(cand) == sha:
                return "igual"
        return "subir"

    def verificar(self, dispositivo: str, esperados: list) -> dict:
        """Valida en disco, de forma independiente a la subida, lo que la app dice haber enviado:
        recalcula el SHA-256 de lo guardado y lo compara con lo esperado.
        estado: ok | falta | distinto (existe pero con otro contenido)."""
        res = []
        cuenta = {"ok": 0, "falta": 0, "distinto": 0}
        for f in esperados:
            rel, size, sha = f["path"], int(f["size"]), str(f["sha256"]).lower()
            final = self.destino_de(dispositivo, rel)
            estado, visto = "falta", ""
            for cand in self._candidatos(final):
                if not cand.is_file():
                    continue
                h = sha256_fichero(cand)
                if cand.stat().st_size == size and h == sha:
                    estado, visto = "ok", h
                    break
                estado, visto = "distinto", h
            cuenta[estado] += 1
            res.append({"path": rel, "estado": estado, "sha256": visto})
        return {"resultado": res, "resumen": {"total": len(esperados), **cuenta}}

    @staticmethod
    def _candidatos(final: Path):
        yield final
        n = 1
        while True:
            c = final.with_name(f"{final.stem}_{n}{final.suffix}")
            if not c.exists():
                return
            yield c
            n += 1

    def colocar(self, parte: Path, final: Path) -> Path:
        """Mueve .part a su sitio sin pisar nada. Atómico en el mismo disco."""
        final.parent.mkdir(parents=True, exist_ok=True)
        with self.lock:
            destino = final
            n = 1
            while destino.exists():
                destino = final.with_name(f"{final.stem}_{n}{final.suffix}")
                n += 1
            os.replace(parte, destino)
            return destino


def crear_handler(alm: Almacen):
    class H(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, fmt, *a):  # silencioso; se registra por evento
            pass

        def _json(self, code: int, obj: dict) -> None:
            data = json.dumps(obj).encode()
            self.send_response(code)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def _auth(self) -> bool:
            import hmac
            # clave vacía en el receptor = sin autenticación (decisión de Ant); con clave se exige siempre
            if alm.token and not hmac.compare_digest(self.headers.get("X-Token", ""), alm.token):
                self._json(401, {"ok": False, "error": "token"})
                return False
            return True

        def _disp(self) -> str:
            return limpiar_dispositivo(self.headers.get("X-Device", "movil"))

        def do_GET(self):
            if not self._auth():
                return
            u = urlparse(self.path)
            if u.path == "/api/v1/ping":
                return self._json(200, {"ok": True, "version": VERSION})
            if u.path == "/api/v1/status":
                with alm.lock:
                    return self._json(200, {"ok": True, "dispositivos": alm.estado})
            self._json(404, {"ok": False})

        def do_POST(self):
            if not self._auth():
                return
            u = urlparse(self.path)
            n = int(self.headers.get("Content-Length", 0))
            body = self.rfile.read(n) if n else b""
            disp = self._disp()
            try:
                if u.path == "/api/v1/manifest":
                    files = json.loads(body.decode())["files"]
                    res = []
                    for f in files:
                        res.append({"path": f["path"], "accion":
                                    alm.decidir(disp, f["path"], int(f["size"]), f["sha256"])})
                    alm.evento(disp, estado="comparando", ultimo_manifest=len(files))
                    return self._json(200, {"ok": True, "resultado": res})
                if u.path == "/api/v1/verify":
                    j = json.loads(body.decode())
                    r = alm.verificar(disp, j["files"])
                    if j.get("prueba"):
                        rs = r["resumen"]
                        alm.evento(disp, ultima_prueba={
                            "hora": time.strftime("%Y-%m-%d %H:%M:%S"), "correcta": rs["ok"] == rs["total"], **rs})
                        if alm.salida:
                            alm.salida(f"[PRUEBA {disp}] {rs['ok']}/{rs['total']} ficheros validados en el PC"
                                       + ("" if rs["ok"] == rs["total"] else
                                          f" (faltan {rs['falta']}, distintos {rs['distinto']})"))
                    return self._json(200, {"ok": True, **r})
                if u.path == "/api/v1/done":
                    r = json.loads(body.decode()) if body else {}
                    alm.evento(disp, estado="terminado", ultima_sync=time.strftime("%Y-%m-%d %H:%M:%S"),
                               ultimo_resumen=r)
                    return self._json(200, {"ok": True})
            except (ValueError, KeyError) as exc:
                alm.evento(disp, errores=1)
                return self._json(400, {"ok": False, "error": str(exc)})
            self._json(404, {"ok": False})

        def do_PUT(self):
            if not self._auth():
                return
            u = urlparse(self.path)
            if u.path != "/api/v1/file":
                return self._json(404, {"ok": False})
            q = parse_qs(u.query)
            disp = self._disp()
            try:
                rel = q["path"][0]
                size = int(q["size"][0])
                sha = q["sha256"][0].lower()
                final = alm.destino_de(disp, rel)
            except (KeyError, ValueError, IndexError) as exc:
                alm.evento(disp, errores=1)
                self.close_connection = True
                return self._json(400, {"ok": False, "error": str(exc)})
            if int(self.headers.get("Content-Length", -1)) != size:
                alm.evento(disp, errores=1)
                self.close_connection = True
                return self._json(400, {"ok": False, "error": "content-length distinto de size"})
            final.parent.mkdir(parents=True, exist_ok=True)
            parte = final.with_name(final.name + f".{os.getpid()}.{threading.get_ident()}.part")
            h = hashlib.sha256()
            restante = size
            try:
                with open(parte, "wb") as f:
                    while restante > 0:
                        b = self.rfile.read(min(CHUNK, restante))
                        if not b:
                            break
                        f.write(b)
                        h.update(b)
                        restante -= len(b)
                    f.flush()
                    os.fsync(f.fileno())
                if restante != 0 or h.hexdigest() != sha:
                    parte.unlink(missing_ok=True)
                    alm.evento(disp, errores=1)
                    self.close_connection = True
                    return self._json(422, {"ok": False, "error": "hash o tamaño no coinciden"})
                dest = alm.colocar(parte, final)
            except OSError as exc:
                parte.unlink(missing_ok=True)
                alm.evento(disp, errores=1)
                self.close_connection = True
                return self._json(500, {"ok": False, "error": str(exc)})
            alm.evento(disp, enviados=1, estado="recibiendo", ultimo_fichero=rel)
            self._json(200, {"ok": True, "sha256": sha, "guardado": dest.name})

    return H


CIERRES_NORMALES = (ConnectionResetError, ConnectionAbortedError, BrokenPipeError, TimeoutError)


class Servidor(ThreadingHTTPServer):
    """Un cierre brusco del móvil (app cerrada, cambio de red, conexión inactiva) no es un
    error del receptor: se registra una línea y no un traceback. Lo inesperado sí lo muestra."""

    def handle_error(self, request, client_address):
        exc = sys.exc_info()[1]
        if isinstance(exc, CIERRES_NORMALES):
            self.cierres = getattr(self, "cierres", 0) + 1
            print(f"[{time.strftime('%H:%M:%S')}] {client_address[0]}: conexión cerrada por el móvil", flush=True)
            return
        super().handle_error(request, client_address)


def crear_servidor(destino: Path, token: str, host: str = "0.0.0.0", puerto: int = 8765):
    alm = Almacen(destino, token)
    srv = Servidor((host, puerto), crear_handler(alm))
    srv.daemon_threads = True
    srv.almacen = alm  # type: ignore[attr-defined]
    return srv


PUERTO_DESCUBRIMIENTO = 8766
CONSULTA = b"CPOC1?"


def iniciar_descubrimiento(puerto_http: int, nombre: str | None = None,
                           puerto_udp: int = PUERTO_DESCUBRIMIENTO, host: str = "0.0.0.0"):
    """Responde a las consultas UDP de las apps ("¿hay algún receptor?") con
    {"n": nombre, "p": puerto_http}. No incluye el token: solo dice que está aquí.
    Devuelve (socket, hilo); el puerto real UDP queda en socket.getsockname()[1]."""
    import socket
    nombre = limpiar_dispositivo(nombre or socket.gethostname())
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    sock.bind((host, puerto_udp))
    respuesta = json.dumps({"app": "copia-poc", "v": 1, "n": nombre, "p": puerto_http}).encode()

    def bucle():
        while True:
            try:
                datos, addr = sock.recvfrom(256)
            except OSError:
                return
            if datos.strip() == CONSULTA:
                try:
                    sock.sendto(respuesta, addr)
                except OSError:
                    pass

    t = threading.Thread(target=bucle, daemon=True)
    t.start()
    return sock, t


def ruta_config_por_defecto() -> Path:
    return Path.home() / ".copia_poc" / "receptor.json"


def cargar_config(ruta: Path) -> dict:
    try:
        d = json.loads(Path(ruta).read_text("utf-8"))
        return d if isinstance(d, dict) else {}
    except (OSError, ValueError):
        return {}


def guardar_config(ruta: Path, destino: str, token: str) -> None:
    ruta = Path(ruta)
    ruta.parent.mkdir(parents=True, exist_ok=True)
    tmp = ruta.with_suffix(".tmp")
    tmp.write_text(json.dumps({"destino": destino, "token": token}, indent=1, ensure_ascii=False), "utf-8")
    try:
        os.chmod(tmp, 0o600)  # el token es secreto; en Windows no tiene efecto
    except OSError:
        pass
    os.replace(tmp, ruta)


def enmascarar(token: str) -> str:
    return token[:2] + "*" * max(len(token) - 2, 0) if len(token) > 2 else "*" * len(token)


def resolver_config(destino_arg, token_arg, ruta: Path):
    """Devuelve (destino, token, origen_destino, origen_token, guardado).
    Argumentos > config guardada. La clave es opcional: token_arg=None significa "no indicada"
    y "" significa "sin clave" a propósito. Si algo cambia lo guardado, se guarda."""
    cfg = cargar_config(ruta)
    destino = destino_arg or cfg.get("destino")
    if token_arg is not None:
        token, ot = token_arg, "argumentos"
    elif isinstance(cfg.get("token"), str):
        token, ot = cfg["token"], "configuración guardada"
    else:
        token, ot = "", "por defecto (sin clave)"
    if not destino:
        raise SystemExit(f"Falta --destino y no hay configuración guardada en {ruta}. "
                         "Arranca una vez con --destino (y --token si quieres clave) y se guardará.")
    if token and len(token) < 8:
        raise SystemExit("la clave, si se usa, debe tener al menos 8 caracteres (o déjala vacía para no usar clave)")
    od = "argumentos" if destino_arg else "configuración guardada"
    guardado = False
    if destino != cfg.get("destino") or token != cfg.get("token", ""):
        guardar_config(ruta, str(destino), token)
        guardado = True
    return str(destino), token, od, ot, guardado


def main() -> None:
    ap = argparse.ArgumentParser(description="Receptor POC de copias de móvil")
    ap.add_argument("--destino", help="carpeta de destino (se guarda para la próxima vez)")
    ap.add_argument("--token", help="clave compartida con la app (opcional; vacía = sin clave; si se usa, mín. 8 caracteres). Se guarda para la próxima vez")
    ap.add_argument("--puerto", type=int, default=8765)
    ap.add_argument("--config", default=None, help=f"archivo de configuración (por defecto {ruta_config_por_defecto()})")
    a = ap.parse_args()
    ruta = Path(a.config) if a.config else ruta_config_por_defecto()
    a.destino, a.token, od, ot, guardado = resolver_config(a.destino, a.token, ruta)
    print(f"Destino: {a.destino}  (de {od})")
    if a.token:
        print(f"Clave:   {enmascarar(a.token)}  (de {ot})")
    else:
        print(f"Clave:   (vacía, SIN autenticación; de {ot})")
        print("Aviso: cualquier dispositivo de la red local puede enviar ficheros a este PC. Usa una clave si la red no es de confianza.")
    print(f"Configuración {'guardada en' if guardado else 'ya guardada en'} {ruta}")
    srv = crear_servidor(Path(a.destino), a.token, puerto=a.puerto)
    srv.almacen.salida = print  # type: ignore[attr-defined]
    try:
        iniciar_descubrimiento(a.puerto)
        print(f"Autodescubrimiento activo (UDP {PUERTO_DESCUBRIMIENTO}): la app puede encontrar este PC.")
    except OSError as exc:
        print(f"Aviso: sin autodescubrimiento ({exc}). La app tendrá que usar IP:puerto a mano.")
    import socket
    ips = {i[4][0] for i in socket.getaddrinfo(socket.gethostname(), None, socket.AF_INET)}
    print(f"Receptor escuchando en puerto {a.puerto}. IPs: {', '.join(sorted(ips))}")
    print(f"Destino: {srv.almacen.destino}")  # type: ignore[attr-defined]
    try:
        srv.serve_forever()
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
