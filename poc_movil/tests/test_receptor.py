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
