import hashlib, json, os, tempfile, threading, unittest, urllib.error, urllib.request
from pathlib import Path
from poc_movil.receptor.receptor import crear_servidor, ruta_segura

TOK = "secreto123"


def sha(b): return hashlib.sha256(b).hexdigest()


class Base(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.srv = crear_servidor(Path(self.tmp.name), TOK, "127.0.0.1", 0)
        self.port = self.srv.server_address[1]
        threading.Thread(target=self.srv.serve_forever, daemon=True).start()

    def tearDown(self):
        self.srv.shutdown(); self.srv.server_close(); self.tmp.cleanup()

    def req(self, method, path, data=None, token=TOK, dev="PixelA", ctype=None):
        r = urllib.request.Request(f"http://127.0.0.1:{self.port}{path}", data=data, method=method)
        r.add_header("X-Token", token); r.add_header("X-Device", dev)
        try:
            with urllib.request.urlopen(r) as x:
                return x.status, json.loads(x.read())
        except urllib.error.HTTPError as e:
            return e.code, json.loads(e.read())

    def put(self, rel, data, dev="PixelA", sha_=None):
        from urllib.parse import quote
        return self.req("PUT", f"/api/v1/file?path={quote(rel)}&size={len(data)}&sha256={sha_ or sha(data)}", data, dev=dev)

    def dest(self, rel, dev="PixelA"): return Path(self.tmp.name) / dev / rel


class T(Base):
    def test_token(self):
        self.assertEqual(self.req("GET", "/api/v1/ping", token="mal")[0], 401)
        self.assertEqual(self.req("GET", "/api/v1/ping")[0], 200)

    def test_sube_y_verifica(self):
        d = os.urandom(3_000_000)
        c, r = self.put("DCIM/a.jpg", d)
        self.assertEqual(c, 200)
        self.assertEqual(self.dest("DCIM/a.jpg").read_bytes(), d)

    def test_hash_malo_no_deja_nada(self):
        c, r = self.put("a.bin", b"hola", sha_=sha(b"otro"))
        self.assertEqual(c, 422)
        self.assertFalse(self.dest("a.bin").exists())
        self.assertEqual([p for p in Path(self.tmp.name).rglob("*.part")], [])

    def test_vacio(self):
        self.assertEqual(self.put("vacio.txt", b"")[0], 200)
        self.assertEqual(self.dest("vacio.txt").read_bytes(), b"")

    def test_no_pisa(self):
        self.put("a.txt", b"uno")
        c, r = self.put("a.txt", b"dos")
        self.assertEqual(c, 200)
        self.assertEqual(self.dest("a.txt").read_bytes(), b"uno")
        self.assertEqual(self.dest("a_1.txt").read_bytes(), b"dos")

    def test_manifest_igual_y_distinto(self):
        self.put("a.txt", b"uno")
        c, r = self.req("POST", "/api/v1/manifest", json.dumps({"files": [
            {"path": "a.txt", "size": 3, "sha256": sha(b"uno")},
            {"path": "b.txt", "size": 3, "sha256": sha(b"tres")},
            {"path": "a.txt".replace("a", "c"), "size": 3, "sha256": sha(b"x")}]}).encode())
        acc = [x["accion"] for x in r["resultado"]]
        self.assertEqual(acc, ["igual", "subir", "subir"])

    def test_manifest_detecta_copia_renombrada(self):
        self.put("a.txt", b"uno"); self.put("a.txt", b"dos")  # a_1.txt = dos
        c, r = self.req("POST", "/api/v1/manifest", json.dumps({"files": [
            {"path": "a.txt", "size": 3, "sha256": sha(b"dos")}]}).encode())
        self.assertEqual(r["resultado"][0]["accion"], "igual")

    def test_rutas_peligrosas(self):
        for rel in ("../fuera.txt", "/etc/x", "a/../../x", ".."):
            c, _ = self.put(rel, b"x")
            self.assertEqual(c, 400, rel)
        self.assertFalse((Path(self.tmp.name).parent / "fuera.txt").exists())
        with self.assertRaises(ValueError):
            ruta_segura("a/../b")

    def test_dos_moviles_separados(self):
        self.put("a.txt", b"uno", dev="A"); self.put("a.txt", b"dos", dev="B")
        self.assertEqual(self.dest("a.txt", "A").read_bytes(), b"uno")
        self.assertEqual(self.dest("a.txt", "B").read_bytes(), b"dos")

    def test_dispositivo_saneado(self):
        self.put("a.txt", b"x", dev="../../malo")
        self.assertFalse((Path(self.tmp.name).parent / "malo").exists())

    def test_tamano_mentiroso(self):
        d = b"abcdef"
        from urllib.parse import quote
        c, r = self.req("PUT", f"/api/v1/file?path=a&size=3&sha256={sha(d)}", d)
        self.assertEqual(c, 400)

    def test_estado_para_panel(self):
        self.put("a.txt", b"x"); self.req("POST", "/api/v1/done", b"{}")
        c, r = self.req("GET", "/api/v1/status")
        d = r["dispositivos"]["PixelA"]
        self.assertEqual(d["enviados"], 1); self.assertIn("ultima_sync", d)

    def test_concurrentes(self):
        res = []
        def w(i): res.append(self.put(f"f{i}.bin", os.urandom(200000), dev="C")[0])
        ts = [threading.Thread(target=w, args=(i,)) for i in range(8)]
        [t.start() for t in ts]; [t.join() for t in ts]
        self.assertEqual(res, [200] * 8)


class Verificacion(Base):
    def lista(self, datos):
        return [{"path": r, "size": len(d), "sha256": sha(d)} for r, d in datos.items()]

    def verify(self, datos, prueba=False, dev="PixelA"):
        body = json.dumps({"files": self.lista(datos), "prueba": prueba}).encode()
        return self.req("POST", "/api/v1/verify", body, dev=dev)

    def test_ok_falta_y_distinto(self):
        datos = {"a.txt": b"aaa", "b/c.bin": b"ccc" * 100, "vacio": b""}
        for r, d in datos.items():
            self.assertEqual(self.put(r, d)[0], 200)
        c, r = self.verify(datos)
        self.assertEqual(r["resumen"], {"total": 3, "ok": 3, "falta": 0, "distinto": 0})
        self.dest("a.txt").write_bytes(b"corrupto")
        self.dest("b/c.bin").unlink()
        c, r = self.verify(datos)
        self.assertEqual({x["path"]: x["estado"] for x in r["resultado"]},
                         {"a.txt": "distinto", "b/c.bin": "falta", "vacio": "ok"})

    def test_copia_renombrada_cuenta_como_ok(self):
        self.put("x.txt", b"uno")
        self.put("x.txt", b"dos")  # queda como x_1.txt
        c, r = self.verify({"x.txt": b"uno"}); self.assertEqual(r["resumen"]["ok"], 1)
        c, r = self.verify({"x.txt": b"dos"}); self.assertEqual(r["resumen"]["ok"], 1)

    def test_prueba_queda_registrada_y_avisa(self):
        avisos = []
        self.srv.almacen.salida = avisos.append
        self.put("a.txt", b"aaa")
        self.verify({"a.txt": b"aaa"}, prueba=True)
        e = self.req("GET", "/api/v1/status")[1]["dispositivos"]["PixelA"]["ultima_prueba"]
        self.assertTrue(e["correcta"]); self.assertEqual(e["total"], 1)
        self.assertIn("1/1", avisos[0])
        self.verify({"a.txt": b"aaa", "z": b"z"}, prueba=True)
        e = self.req("GET", "/api/v1/status")[1]["dispositivos"]["PixelA"]["ultima_prueba"]
        self.assertFalse(e["correcta"]); self.assertEqual(e["falta"], 1)

    def test_ruta_peligrosa_no_sale_de_la_carpeta(self):
        c, r = self.verify({"../../etc/passwd": b"x"})
        self.assertEqual(c, 400)

    def test_requiere_token(self):
        self.assertEqual(self.req("POST", "/api/v1/verify", b"{}", token="mal")[0], 401)


class SinClave(Base):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.srv = crear_servidor(Path(self.tmp.name), "", "127.0.0.1", 0)
        self.port = self.srv.server_address[1]
        threading.Thread(target=self.srv.serve_forever, daemon=True).start()

    def test_funciona_sin_clave(self):
        self.assertEqual(self.req("GET", "/api/v1/ping", token="")[0], 200)
        c, r = self.req("PUT", f"/api/v1/file?path=a.txt&size=4&sha256={sha(b'hola')}", b"hola", token="")
        self.assertEqual(c, 200)
        body = json.dumps({"files": [{"path": "a.txt", "size": 4, "sha256": sha(b"hola")}]}).encode()
        self.assertEqual(self.req("POST", "/api/v1/verify", body, token="")[1]["resumen"]["ok"], 1)


class ConClaveSigueExigiendola(Base):
    def test_sin_cabecera_o_mala_da_401(self):
        for t in ("", "mal"):
            self.assertEqual(self.req("GET", "/api/v1/ping", token=t)[0], 401)
            self.assertEqual(self.req("POST", "/api/v1/verify", b"{}", token=t)[0], 401)


class Config(unittest.TestCase):
    def setUp(self):
        from poc_movil.receptor import receptor as R
        self.R = R
        self.tmp = tempfile.TemporaryDirectory()
        self.ruta = Path(self.tmp.name) / "sub" / "receptor.json"

    def tearDown(self): self.tmp.cleanup()

    def test_primera_vez_guarda_y_luego_sin_argumentos_usa_lo_guardado(self):
        r = self.R.resolver_config("/datos", "clave12345", self.ruta)
        self.assertEqual(r, ("/datos", "clave12345", "argumentos", "argumentos", True))
        r = self.R.resolver_config(None, None, self.ruta)
        self.assertEqual(r, ("/datos", "clave12345", "configuración guardada", "configuración guardada", False))

    def test_argumentos_nuevos_se_guardan(self):
        self.R.resolver_config("/a", "clave12345", self.ruta)
        r = self.R.resolver_config("/b", None, self.ruta)
        self.assertEqual((r[0], r[1], r[2], r[3], r[4]), ("/b", "clave12345", "argumentos", "configuración guardada", True))
        self.assertEqual(self.R.resolver_config(None, None, self.ruta)[0], "/b")
        self.assertEqual(self.R.resolver_config(None, "otraclave99", self.ruta)[1], "otraclave99")
        self.assertEqual(self.R.resolver_config(None, None, self.ruta)[1], "otraclave99")

    def test_mismos_argumentos_no_reescriben(self):
        self.R.resolver_config("/a", "clave12345", self.ruta)
        self.assertFalse(self.R.resolver_config("/a", "clave12345", self.ruta)[4])

    def test_clave_opcional_y_vacia(self):
        r = self.R.resolver_config("/a", None, self.ruta)
        self.assertEqual((r[1], r[3]), ("", "por defecto (sin clave)"))
        self.R.resolver_config("/a", "clave12345", self.ruta)
        self.assertEqual(self.R.resolver_config(None, "", self.ruta)[1:4], ("", "configuración guardada", "argumentos"))
        self.assertEqual(self.R.resolver_config(None, None, self.ruta)[1], "")  # lo vacío también se guardó

    def test_sin_nada_o_token_corto_da_error(self):
        with self.assertRaises(SystemExit): self.R.resolver_config(None, None, self.ruta)
        with self.assertRaises(SystemExit): self.R.resolver_config("/a", "corta", self.ruta)
        self.assertFalse(self.ruta.exists())  # un token inválido no se guarda

    def test_config_corrupta_se_ignora(self):
        self.ruta.parent.mkdir(parents=True); self.ruta.write_text("{no json")
        with self.assertRaises(SystemExit): self.R.resolver_config(None, None, self.ruta)
        self.assertEqual(self.R.resolver_config("/a", "clave12345", self.ruta)[4], True)

    def test_mascara(self):
        self.assertEqual(self.R.enmascarar("clave12345"), "cl********")
        self.assertNotIn("ave12345", self.R.enmascarar("clave12345"))


class CierreDelCliente(Base):
    def _reset(self, parcial):
        import socket, struct, io, contextlib, time
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(buf):
            c = socket.create_connection(("127.0.0.1", self.port))
            if parcial:
                c.sendall(b"PUT /api/v1/file?path=a.bin&size=1000&sha256=" + b"0" * 64 +
                          b" HTTP/1.1\r\nX-Token: " + TOK.encode() + b"\r\nX-Device: PixelA\r\nContent-Length: 1000\r\n\r\nabc")
            time.sleep(0.2)
            c.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
            c.close()  # RST, como un móvil que se va de golpe
            time.sleep(0.5)
        return buf.getvalue()

    def test_reset_en_conexion_inactiva_sin_traceback(self):
        out = self._reset(False)
        self.assertNotIn("Traceback", out)
        self.assertEqual(self.put("ok.txt", b"hola")[0], 200)  # sigue sirviendo

    def test_reset_a_mitad_de_subida_sin_traceback_ni_fichero(self):
        out = self._reset(True)
        self.assertNotIn("Traceback", out)
        self.assertFalse(self.dest("a.bin").exists())
        self.assertEqual(self.put("ok.txt", b"hola")[0], 200)

    def test_error_inesperado_si_muestra_traceback(self):
        import io, contextlib
        buf = io.StringIO()
        try:
            raise ValueError("fallo raro")
        except ValueError:
            with contextlib.redirect_stderr(buf):
                self.srv.handle_error(None, ("1.2.3.4", 1))
        self.assertIn("Traceback", buf.getvalue())


class Descubrimiento(unittest.TestCase):
    def test_responde_a_consulta_y_no_a_otra_cosa(self):
        import socket
        from poc_movil.receptor.receptor import iniciar_descubrimiento, CONSULTA
        sock, _ = iniciar_descubrimiento(8765, "Mi PC", puerto_udp=0, host="127.0.0.1")
        puerto = sock.getsockname()[1]
        c = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); c.settimeout(2)
        try:
            c.sendto(b"basura", ("127.0.0.1", puerto))
            c.sendto(CONSULTA, ("127.0.0.1", puerto))
            datos, _ = c.recvfrom(512)
            r = json.loads(datos)
            self.assertEqual((r["n"], r["p"], r["app"]), ("Mi PC", 8765, "copia-poc"))
            self.assertNotIn("token", datos.decode().lower())
            c.settimeout(0.3)
            with self.assertRaises(socket.timeout):
                c.recvfrom(512)  # la basura no recibió respuesta
        finally:
            c.close(); sock.close()


if __name__ == "__main__":
    unittest.main()
