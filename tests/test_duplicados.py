import os, tempfile, unittest
from pathlib import Path

from copyfiles_app.dup_rules import ReglaInvalida, decidir_grupo, parsear_reglas
from copyfiles_app.duplicate_engine import DuplicateEngine, DuplicateOptions
from copyfiles_app.filters import MaskFilter
from copyfiles_app.persistence import HashCache


def engine(tmp):
    return DuplicateEngine(hash_cache=HashCache(Path(tmp) / "h.db"), checkpoint_path=Path(tmp) / "dk.json")


def buscar(tmp, rutas, **kw):
    kw.setdefault("incluir_otros", True)
    return engine(tmp).buscar_duplicados([str(r) for r in rutas], DuplicateOptions(**kw),
                                         lambda t: None, lambda a, b: None)


def w(p, data):
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(data)
    return p


class Cribas(unittest.TestCase):
    def montar(self, tmp):
        t = Path(tmp)
        w(t / "a/x.jpg", b"A" * 1000); w(t / "b/x_copia.jpg", b"A" * 1000)
        w(t / "a/mismo_tam.jpg", b"B" * 1000)            # mismo tamaño, otro contenido
        w(t / "a/unico.jpg", b"C" * 5000)                # tamaño único
        big = b"H" * 200000
        w(t / "a/big1.bin", big); w(t / "b/big2.bin", big[:-1] + b"X")  # difieren solo al final
        return t

    def test_criba_tamano_encuentra_solo_duplicados_reales_y_hashea_menos(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = self.montar(tmp)
            dup, met = buscar(tmp, [t], modo_criba="tamano", hash_parcial=False)
            grupos = [sorted(os.path.basename(n.path) for n in v) for v in dup.values()]
            self.assertEqual(grupos, [["x.jpg", "x_copia.jpg"]])
            self.assertEqual(met["ficheros"], 7)
            self.assertLess(met["hasheados"], 7)

    def test_modo_completo_hashea_todo_y_da_mismo_resultado(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = self.montar(tmp)
            dup, met = buscar(tmp, [t], modo_criba="completo")
            self.assertEqual(met["hasheados"], met["ficheros"])
            self.assertEqual(len(dup), 1)

    def test_hash_parcial_descarta_grandes_distintos(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            a = b"H" * 300000
            w(t / "g1.bin", a); w(t / "g2.bin", b"Z" + a[1:])  # difieren en cabecera
            dup, met = buscar(tmp, [t], hash_parcial=True)
            self.assertEqual(dup, {})
            self.assertEqual(met["hasheados"], 0)

    def test_hash_parcial_no_da_falsos_positivos_si_difieren_en_medio(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            a = bytearray(b"H" * 300000)
            b = bytearray(a); b[150000] = 0
            w(t / "g1.bin", bytes(a)); w(t / "g2.bin", bytes(b))
            dup, _ = buscar(tmp, [t], hash_parcial=True)
            self.assertEqual(dup, {})  # pasa la cabecera/cola, el hash completo los separa

    def test_mascaras_y_vacios(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            w(t / "a.jpg", b"1" * 10); w(t / "b.jpg", b"1" * 10)
            w(t / "a.tmp", b"1" * 10); w(t / "vacio1.jpg", b""); w(t / "vacio2.jpg", b"")
            dup, _ = buscar(tmp, [t], mascara_excluir="*.tmp")
            self.assertEqual(len(dup), 1)
            self.assertEqual(sorted(os.path.basename(n.path) for n in list(dup.values())[0]), ["a.jpg", "b.jpg"])
            dup2, _ = buscar(tmp, [t], mascara_incluir="b.*")
            self.assertEqual(dup2, {})

    def test_varios_hilos_mismo_resultado(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            for i in range(30):
                w(t / f"d{i}/f.jpg", b"%d" % (i % 5) * 50)
            r1, _ = buscar(tmp, [t], max_hilos=1)
            r8, _ = buscar(tmp, [t], max_hilos=8)
            norm = lambda d: sorted(sorted(n.path for n in v) for v in d.values())
            self.assertEqual(norm(r1), norm(r8))
            self.assertEqual(len(r1), 5)


class Mascaras(unittest.TestCase):
    def test_mascaras(self):
        m = MaskFilter("*.jpg;IMG_*", "*_thumb.*")
        self.assertTrue(m.acepta("IMG_1.PNG"))
        self.assertTrue(m.acepta("a.JPG"))
        self.assertFalse(m.acepta("a_thumb.jpg"))
        self.assertFalse(m.acepta("doc.txt"))
        self.assertTrue(MaskFilter().acepta("lo que sea"))


class Reglas(unittest.TestCase):
    R = ["/f/Originales/a.jpg", "/f/Descargas/a (1).jpg", "/f/Backup/copia_a.jpg"]

    def test_preferir_y_evitar_ruta(self):
        d = decidir_grupo(self.R, parsear_reglas("preferir_ruta: originales"))
        self.assertEqual([p for p, a in d.items() if a == "MANTENER"], ["/f/Originales/a.jpg"])
        d = decidir_grupo(self.R, parsear_reglas("evitar_ruta: descargas|backup"))
        self.assertEqual([p for p, a in d.items() if a == "MANTENER"], ["/f/Originales/a.jpg"])

    def test_nombre_y_orden_de_reglas(self):
        reglas = parsear_reglas("evitar_nombre: \\(\\d+\\)\nnombre_mas_corto")
        d = decidir_grupo(self.R, reglas)
        self.assertEqual([p for p, a in d.items() if a == "MANTENER"], ["/f/Originales/a.jpg"])

    def test_regla_sin_coincidencias_no_vacia_candidatos(self):
        d = decidir_grupo(self.R, parsear_reglas("preferir_ruta: NOEXISTE"))
        self.assertEqual(sum(a == "MANTENER" for a in d.values()), 1)

    def test_evitar_todo_siempre_deja_una(self):
        d = decidir_grupo(self.R, parsear_reglas("evitar_ruta: ."))
        self.assertEqual(sum(a == "MANTENER" for a in d.values()), 1)

    def test_proteger_nunca_elimina(self):
        d = decidir_grupo(self.R, parsear_reglas("preferir_ruta: descargas"), proteger_regex="backup")
        self.assertEqual(d["/f/Backup/copia_a.jpg"], "MANTENER")
        self.assertEqual(d["/f/Descargas/a (1).jpg"], "MANTENER")
        self.assertEqual(d["/f/Originales/a.jpg"], "ELIMINAR")

    def test_fecha(self):
        with tempfile.TemporaryDirectory() as tmp:
            a, b = Path(tmp) / "a.jpg", Path(tmp) / "b.jpg"
            a.write_bytes(b"1"); b.write_bytes(b"1")
            os.utime(a, (2000, 2000)); os.utime(b, (1000, 1000))
            d = decidir_grupo([str(a), str(b)], parsear_reglas("mas_antiguo"))
            self.assertEqual(d[str(b)], "MANTENER")
            d = decidir_grupo([str(a), str(b)], parsear_reglas("mas_reciente"))
            self.assertEqual(d[str(a)], "MANTENER")

    def test_determinista(self):
        d1 = decidir_grupo(self.R, [])
        d2 = decidir_grupo(list(reversed(self.R)), [])
        self.assertEqual(d1, d2)

    def test_errores(self):
        for malo in ("preferir_ruta", "preferir_ruta: [", "inventada: x"):
            with self.assertRaises(ReglaInvalida):
                parsear_reglas(malo)
        self.assertEqual(parsear_reglas("# comentario\n\nmas_antiguo"), parsear_reglas("mas_antiguo"))

    def test_regex_con_dos_puntos(self):
        r = parsear_reglas("preferir_ruta: C:\\\\Fotos")
        self.assertEqual(r[0].patron, "C:\\\\Fotos")


if __name__ == "__main__":
    unittest.main()
