"""Matriz de cobertura pedida por Ant: existencia, topologías, tamaños.
Cada test lleva en el nombre el código del caso (ver MATRIZ_COBERTURA.md)."""
import hashlib, os, tempfile, unittest
from pathlib import Path
from types import SimpleNamespace

from copyfiles_app.adb_source import (AdbClient, AndroidExporter, AndroidImporter, AdbError,
                                      carpeta_staging, staging_raiz_para)
from copyfiles_app.duplicate_engine import DuplicateEngine, DuplicateOptions
from copyfiles_app.mirror_engine import CUARENTENA, MirrorEngine
from copyfiles_app.models import AppConfig
from copyfiles_app.persistence import HashCache
from copyfiles_app.sync_engine import SyncEngine, SyncEngineMulti
from tests.fakes import FakeAdb

HIST = SimpleNamespace(append=lambda *a, **k: None)
NOLOG = lambda m, n="": None


def w(p, data=b"", mtime=None):
    p = Path(p)
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(data)
    if mtime:
        os.utime(p, (mtime, mtime))
    return p


def ficheros(raiz, excluir_cuarentena=True):
    raiz = Path(raiz)
    if not raiz.exists():
        return {}
    return {p.relative_to(raiz).as_posix(): p.read_bytes() for p in sorted(raiz.rglob("*"))
            if p.is_file() and not (excluir_cuarentena and CUARENTENA in p.parts)}


def sync(t, origenes, destino, extras=(), logs=None, **kw):
    kw.setdefault("patron_renombrado", "{nombre_origen}")
    kw.setdefault("chk_otros", True)  # los tests usan extensiones que no son foto
    kw.setdefault("chk_videos", True)
    cfg = AppConfig(origen=str(origenes[0]), destino=str(destino), destinos_extra="\n".join(map(str, extras)),
                    origenes_extra="\n".join(map(str, origenes[1:])), **kw)
    eng = SyncEngineMulti(cfg, (lambda m, n="": logs.append((n, m))) if logs is not None else NOLOG,
                          lambda n: None, history=HIST, checkpoint_path=Path(t) / "ck.json")
    eng.iniciar()
    return eng


def adb(m):
    f = FakeAdb(m)
    return AdbClient("adb", runner=f), f


def importar(client, serial, staging_base, **kw):
    imp = AndroidImporter(client, serial, ["/sdcard"], carpeta_staging(staging_base, serial), NOLOG,
                          lambda n: None, hilos=2, checkpoint_path=Path(staging_base).parent / f"ck_{serial}.json",
                          pausa_reintento=0, **kw)
    return imp.iniciar()


# =========================== A. EXISTENCIA (1 origen -> 1 destino) ===========================
class A_Existencia(unittest.TestCase):
    def test_A1_solo_en_origen_se_copia(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "o/a.jpg", b"A")
            sync(t, [t / "o"], t / "d")
            self.assertEqual(ficheros(t / "d"), {"a.jpg": b"A"})
            self.assertEqual(ficheros(t / "o"), {"a.jpg": b"A"})

    def test_A2_en_ambos_identico_no_duplica_ni_pisa(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "o/a.jpg", b"A"); w(t / "d/a.jpg", b"A", 1000)
            sync(t, [t / "o"], t / "d")
            self.assertEqual(list(ficheros(t / "d")), ["a.jpg"])
            self.assertEqual(int((t / "d/a.jpg").stat().st_mtime), 1000)  # no se reescribió

    def test_A3_en_ambos_distinto_renombrar_conserva_las_dos(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "o/a.jpg", b"NUEVO"); w(t / "d/a.jpg", b"VIEJO")
            sync(t, [t / "o"], t / "d", colision="renombrar")
            f = ficheros(t / "d")
            self.assertEqual(f["a.jpg"], b"VIEJO")
            self.assertEqual(sorted(f.values()), [b"NUEVO", b"VIEJO"])

    def test_A3b_en_ambos_distinto_omitir_deja_el_destino_intacto(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "o/a.jpg", b"NUEVO"); w(t / "d/a.jpg", b"VIEJO")
            sync(t, [t / "o"], t / "d", colision="omitir")
            self.assertEqual(ficheros(t / "d"), {"a.jpg": b"VIEJO"})

    def test_A4_solo_en_destino_se_mantiene_en_copia_y_en_mover(self):
        for mover in (False, True):
            with tempfile.TemporaryDirectory() as tmp:
                t = Path(tmp); w(t / "o/a.jpg", b"A"); w(t / "d/solo_destino.jpg", b"S")
                sync(t, [t / "o"], t / "d", modo_mover=mover)
                self.assertEqual(ficheros(t / "d")["solo_destino.jpg"], b"S")

    def test_A5_mismo_contenido_con_otro_nombre_por_defecto_se_copia_y_con_opcion_se_salta(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "o/nuevo.jpg", b"CONTENIDO"); w(t / "d/otro_nombre.jpg", b"CONTENIDO")
            sync(t, [t / "o"], t / "d")
            self.assertEqual(sorted(ficheros(t / "d")), ["nuevo.jpg", "otro_nombre.jpg"])
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "o/nuevo.jpg", b"CONTENIDO"); w(t / "d/otro_nombre.jpg", b"CONTENIDO")
            sync(t, [t / "o"], t / "d", saltar_mismo_contenido=True)
            self.assertEqual(sorted(ficheros(t / "d")), ["otro_nombre.jpg"])

    def test_A6_mover_con_contenido_ya_en_destino_borra_origen_solo_tras_verificar(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "o/a.jpg", b"A"); w(t / "d/a.jpg", b"A")
            sync(t, [t / "o"], t / "d", modo_mover=True)
            self.assertEqual(ficheros(t / "o"), {})
            self.assertEqual(ficheros(t / "d"), {"a.jpg": b"A"})

    def test_A7_espejo_destino_solo_se_mantiene_y_con_borrado_va_a_cuarentena(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "o/a", b"A"); w(t / "d/solo", b"S")
            MirrorEngine(str(t / "o"), [str(t / "d")], NOLOG).ejecutar()
            self.assertIn("solo", ficheros(t / "d"))
            MirrorEngine(str(t / "o"), [str(t / "d")], NOLOG, borrar_sobrantes=True).ejecutar()
            self.assertNotIn("solo", ficheros(t / "d"))
            self.assertEqual(len(list((t / "d" / CUARENTENA).rglob("solo"))), 1)

    def test_A8_espejo_en_ambos_distinto_actualiza_e_identico_no_toca(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            w(t / "o/igual", b"I", 500); w(t / "d/igual", b"I", 500)
            w(t / "o/dif", b"NUEVO", 900); w(t / "d/dif", b"viejo!!", 100)
            MirrorEngine(str(t / "o"), [str(t / "d")], NOLOG).ejecutar()
            self.assertEqual(ficheros(t / "d"), {"igual": b"I", "dif": b"NUEVO"})


# =========================== B1. 2 DISCOS -> 1 DISCO ===========================
class B1_DosDiscosAUno(unittest.TestCase):
    def montar(self, t):
        w(t / "A/solo_a.jpg", b"A1"); w(t / "B/solo_b.jpg", b"B1")
        w(t / "A/ambos_igual.jpg", b"IGUAL"); w(t / "B/ambos_igual.jpg", b"IGUAL")
        w(t / "A/ambos_dist.jpg", b"DE_A"); w(t / "B/ambos_dist.jpg", b"DE_B")

    def test_B1a_cada_caso_de_existencia_entre_origenes_y_destino_vacio(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); self.montar(t)
            sync(t, [t / "A", t / "B"], t / "D")
            f = ficheros(t / "D")
            self.assertEqual(f["solo_a.jpg"], b"A1"); self.assertEqual(f["solo_b.jpg"], b"B1")
            self.assertEqual(sorted(k for k in f if k.startswith("ambos_igual")), ["ambos_igual.jpg"])
            dist = sorted(v for k, v in f.items() if k.startswith("ambos_dist"))
            self.assertEqual(dist, [b"DE_A", b"DE_B"])  # ninguno se pierde
            self.assertEqual(ficheros(t / "A")["solo_a.jpg"], b"A1")  # orígenes intactos

    def test_B1b_destino_ya_con_ficheros_idempotente(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); self.montar(t)
            sync(t, [t / "A", t / "B"], t / "D")
            antes = ficheros(t / "D")
            # segunda ejecución sin checkpoint
            for c in t.glob("ck*.json"):
                c.unlink()
            sync(t, [t / "A", t / "B"], t / "D")
            self.assertEqual(ficheros(t / "D"), antes)

    def test_B1c_mover_desde_dos_discos(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); self.montar(t)
            sync(t, [t / "A", t / "B"], t / "D", modo_mover=True)
            self.assertEqual(ficheros(t / "A"), {}); self.assertEqual(ficheros(t / "B"), {})
            self.assertEqual(len(ficheros(t / "D")), 5)  # 3 + las 2 versiones distintas

    def test_B1d_patron_secuencial_sin_colisiones_entre_origenes(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            for i in range(3):
                w(t / f"A/a{i}.jpg", b"a%d" % i); w(t / f"B/b{i}.jpg", b"b%d" % i)
            sync(t, [t / "A", t / "B"], t / "D", patron_renombrado="FOTO_{secuencial}")
            self.assertEqual(sorted(ficheros(t / "D")), [f"FOTO_000{i}.jpg" for i in range(1, 7)])

    def test_B1e_dos_discos_con_saltar_mismo_contenido_no_duplica_con_secuencial(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "A/x.jpg", b"MISMO"); w(t / "B/y.jpg", b"MISMO")
            sync(t, [t / "A", t / "B"], t / "D", patron_renombrado="FOTO_{secuencial}",
                 saltar_mismo_contenido=True)
            self.assertEqual(len(ficheros(t / "D")), 1)

    def test_B1f_origen_ilegible_no_impide_el_otro(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "B/b.jpg", b"B")
            logs = []
            sync(t, [t / "NO_EXISTE", t / "B"], t / "D", logs=logs)
            self.assertEqual(ficheros(t / "D"), {"b.jpg": b"B"})
            self.assertTrue(any(n == "error" for n, _ in logs))

    def test_B1g_origen_igual_a_destino_o_dentro_rechazado(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "A/a.jpg", b"A"); w(t / "D/x.jpg", b"X")
            logs = []
            sync(t, [t / "A", t / "D"], t / "D", logs=logs)  # el 2º origen es el propio destino
            self.assertTrue(any("no puede" in m for _, m in logs))
            self.assertEqual(sorted(ficheros(t / "D")), ["a.jpg", "x.jpg"])


# =========================== B2. 2 MÓVILES -> 1 DISCO ===========================
class B2_DosMovilesAUno(unittest.TestCase):
    def moviles(self):
        return {"AAA": {"/sdcard/DCIM/Camera/IMG_1.jpg": (b"FOTO_MOVIL_A", 1000),
                        "/sdcard/DCIM/Camera/comun.jpg": (b"COMUN", 1000),
                        "/sdcard/Pictures/solo_a.png": (b"SA", 1000)},
                "BBB": {"/sdcard/DCIM/Camera/IMG_1.jpg": (b"FOTO_MOVIL_B", 2000),  # misma ruta, otro contenido
                        "/sdcard/DCIM/Camera/comun.jpg": (b"COMUN", 2000),
                        "/sdcard/WhatsApp/solo_b.jpg": (b"SB", 2000)}}

    def test_B2a_misma_ruta_en_dos_moviles_no_se_pisa_en_el_volcado(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); c, _ = adb(self.moviles()); base = t / "D_android_staging"
            self.assertEqual(importar(c, "AAA", base)["errores"], 0)
            self.assertEqual(importar(c, "BBB", base)["errores"], 0)
            self.assertEqual((base / "AAA/DCIM/Camera/IMG_1.jpg").read_bytes(), b"FOTO_MOVIL_A")
            self.assertEqual((base / "BBB/DCIM/Camera/IMG_1.jpg").read_bytes(), b"FOTO_MOVIL_B")

    def test_B2b_de_los_dos_moviles_al_disco_se_conserva_todo_y_lo_comun_una_vez(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); c, _ = adb(self.moviles()); base = t / "D_android_staging"
            importar(c, "AAA", base); importar(c, "BBB", base)
            sync(t, [base], t / "D", patron_renombrado="{nombre_origen}", saltar_mismo_contenido=True)
            f = ficheros(t / "D")
            self.assertEqual(sorted(v for k, v in f.items() if k.startswith("IMG_1")),
                             [b"FOTO_MOVIL_A", b"FOTO_MOVIL_B"])
            self.assertEqual(sum(1 for v in f.values() if v == b"COMUN"), 1)
            self.assertIn(b"SA", f.values()); self.assertIn(b"SB", f.values())

    def test_B2c_movil_no_se_toca_por_defecto(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); m = self.moviles(); c, _ = adb(m)
            antes = {s: dict(v) for s, v in m.items()}
            importar(c, "AAA", t / "st"); importar(c, "BBB", t / "st")
            self.assertEqual(m, antes)

    def test_B2d_borrado_opcional_solo_borra_lo_verificado_de_cada_movil(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); m = self.moviles(); c, _ = adb(m)
            importar(c, "AAA", t / "st", borrar_tras_verificar=True)
            self.assertEqual(m["AAA"], {})
            self.assertEqual(len(m["BBB"]), 3)

    def test_B2e_un_movil_falla_el_otro_se_importa(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); m = self.moviles(); f = FakeAdb(m); c = AdbClient("adb", runner=f)
            real = f.__call__

            def runner(cmd, **kw):
                if "-s" in cmd and cmd[cmd.index("-s") + 1] == "AAA" and "pull" in cmd:
                    return SimpleNamespace(returncode=1, stdout=b"", stderr=b"device offline")
                return real(cmd, **kw)
            c = AdbClient("adb", runner=runner)
            ra = importar(c, "AAA", t / "st")
            rb = importar(c, "BBB", t / "st")
            self.assertGreater(ra["errores"], 0); self.assertEqual(rb["errores"], 0)
            self.assertEqual(len(m["AAA"]), 3)

    def test_B2f_staging_hermano_del_destino_y_raiz_rechazada(self):
        self.assertEqual(staging_raiz_para("/x/Fotos").name, "Fotos_android_staging")
        self.assertEqual(staging_raiz_para("/x/Fotos").parent, Path("/x"))
        with self.assertRaises(AdbError):
            staging_raiz_para("/")


# =========================== B3. 1 DISCO -> 2 MÓVILES ===========================
class B3_DiscoADosMoviles(unittest.TestCase):
    def exportar(self, c, serial, local, remoto="/sdcard/Backup", **kw):
        return AndroidExporter(c, serial, local, remoto, NOLOG, **kw).iniciar()

    def test_B3a_no_existe_en_ninguno_se_envia_a_ambos_verificado(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "L/a.jpg", b"A"); w(t / "L/s/b.jpg", b"BB")
            m = {"M1": {}, "M2": {}}; c, _ = adb(m)
            for s in ("M1", "M2"):
                r = self.exportar(c, s, t / "L")
                self.assertEqual((r["enviados"], r["errores"]), (2, 0))
                self.assertEqual({p: d for p, (d, _) in m[s].items()},
                                 {"/sdcard/Backup/a.jpg": b"A", "/sdcard/Backup/s/b.jpg": b"BB"})

    def test_B3b_existe_igual_en_uno_y_no_en_el_otro(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "L/a.jpg", b"A")
            m = {"M1": {"/sdcard/Backup/a.jpg": (b"A", 5)}, "M2": {}}; c, f = adb(m)
            r1 = self.exportar(c, "M1", t / "L"); r2 = self.exportar(c, "M2", t / "L")
            self.assertEqual((r1["iguales"], r1["enviados"]), (1, 0))
            self.assertEqual((r2["iguales"], r2["enviados"]), (0, 1))
            self.assertEqual(len([a for s, a in f.log if s == "M1" and a[0] == "push"]), 0)

    def test_B3c_existe_distinto_se_envia_con_otro_nombre_sin_pisar(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "L/a.jpg", b"NUEVO")
            m = {"M1": {"/sdcard/Backup/a.jpg": (b"VIEJO", 5)}, "M2": {}}; c, _ = adb(m)
            r = self.exportar(c, "M1", t / "L")
            self.assertEqual((r["renombrados"], r["enviados"], r["errores"]), (1, 1, 0))
            self.assertEqual(m["M1"]["/sdcard/Backup/a.jpg"][0], b"VIEJO")
            self.assertEqual(m["M1"]["/sdcard/Backup/a_1.jpg"][0], b"NUEVO")

    def test_B3d_solo_en_el_movil_se_mantiene(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "L/a.jpg", b"A")
            m = {"M1": {"/sdcard/Backup/solo_movil.jpg": (b"S", 5)}}; c, _ = adb(m)
            self.exportar(c, "M1", t / "L")
            self.assertEqual(m["M1"]["/sdcard/Backup/solo_movil.jpg"][0], b"S")

    def test_B3e_segunda_ejecucion_idempotente(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "L/a.jpg", b"A")
            m = {"M1": {}}; c, _ = adb(m)
            self.exportar(c, "M1", t / "L"); r = self.exportar(c, "M1", t / "L")
            self.assertEqual((r["enviados"], r["iguales"]), (0, 1))
            self.assertEqual(len(m["M1"]), 1)  # sin .part ni duplicados

    def test_B3f_envio_corrupto_se_detecta_y_no_deja_restos(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "L/a.jpg", b"AAAA")
            m = {"M1": {}}; f = FakeAdb(m); real = f.__call__

            def runner(cmd, **kw):
                res = real(cmd, **kw)
                if "push" in cmd:
                    m["M1"][cmd[-1]] = (b"AAAX", 0)  # mismo tamaño, otro contenido
                return res
            c = AdbClient("adb", runner=runner)
            r = AndroidExporter(c, "M1", t / "L", "/sdcard/Backup", NOLOG).iniciar()
            self.assertEqual((r["enviados"], r["errores"]), (0, 1))
            self.assertEqual(m["M1"], {})


# =========================== B4. 1 MÓVIL -> 2 DISCOS ===========================
class B4_MovilADosDiscos(unittest.TestCase):
    def test_B4a_no_existe_en_ninguno_se_copia_a_los_dos_verificado(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); m = {"M": {"/sdcard/DCIM/a.jpg": (b"A", 1), "/sdcard/DCIM/b.jpg": (b"BB", 1)}}
            c, _ = adb(m); base = t / "D1_android_staging"
            importar(c, "M", base)
            sync(t, [base], t / "D1", extras=[t / "D2"], verificar_copia="hash")
            for d in ("D1", "D2"):
                self.assertEqual(sorted(ficheros(t / d).values()), [b"A", b"BB"], d)

    def test_B4b_existe_en_un_disco_y_en_el_otro_no(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); m = {"M": {"/sdcard/DCIM/a.jpg": (b"A", 1)}}
            c, _ = adb(m); base = t / "D1_android_staging"; importar(c, "M", base)
            w(t / "D1/a.jpg", b"A")  # ya en D1, no en D2
            sync(t, [base], t / "D1", extras=[t / "D2"])
            self.assertEqual(ficheros(t / "D1"), {"a.jpg": b"A"})
            self.assertEqual(ficheros(t / "D2"), {"a.jpg": b"A"})

    def test_B4c_existe_distinto_en_un_disco_se_conservan_ambas_versiones(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); m = {"M": {"/sdcard/DCIM/a.jpg": (b"DEL_MOVIL", 1)}}
            c, _ = adb(m); base = t / "D1_android_staging"; importar(c, "M", base)
            w(t / "D2/a.jpg", b"OTRA_COSA")  # distinto en D2
            sync(t, [base], t / "D1", extras=[t / "D2"])
            self.assertEqual(ficheros(t / "D1"), {"a.jpg": b"DEL_MOVIL"})
            self.assertEqual(sorted(ficheros(t / "D2").values()), [b"DEL_MOVIL", b"OTRA_COSA"])

    def test_B4d_solo_en_destino_se_mantiene_y_el_movil_no_se_toca(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); m = {"M": {"/sdcard/DCIM/a.jpg": (b"A", 1)}}
            c, _ = adb(m); base = t / "D1_android_staging"; importar(c, "M", base)
            w(t / "D1/solo_d1.jpg", b"S1"); w(t / "D2/solo_d2.jpg", b"S2")
            sync(t, [base], t / "D1", extras=[t / "D2"])
            self.assertEqual(ficheros(t / "D1")["solo_d1.jpg"], b"S1")
            self.assertEqual(ficheros(t / "D2")["solo_d2.jpg"], b"S2")
            self.assertEqual(len(m["M"]), 1)

    def test_B4e_un_disco_lleno_no_borra_nada_del_movil(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); m = {"M": {"/sdcard/DCIM/a.jpg": (b"A", 1)}}
            c, _ = adb(m); base = t / "D1_android_staging"
            importar(c, "M", base, borrar_tras_verificar=False)
            real = SyncEngine._copiar_con_seguridad

            def falla(self, a, b):
                if str(t / "D2") in str(b):
                    raise OSError("disco lleno")
                return real(self, a, b)
            with mock.patch.object(SyncEngine, "_copiar_con_seguridad", falla):
                sync(t, [base], t / "D1", extras=[t / "D2"], modo_mover=True)
            self.assertEqual(len(m["M"]), 1)
            self.assertEqual(len(ficheros(base)), 1)  # el volcado intermedio también se conserva

    def test_B4f_espejo_de_carpeta_importada_a_dos_discos_con_estados_distintos(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            w(t / "S/a", b"A", 100); w(t / "S/b", b"B", 100)
            w(t / "D1/a", b"A", 100)                 # D1 ya tiene a
            w(t / "D2/b", b"viejo", 5); w(t / "D2/extra", b"E")  # D2 tiene b distinto y un extra
            MirrorEngine(str(t / "S"), [str(t / "D1"), str(t / "D2")], NOLOG).ejecutar()
            self.assertEqual(ficheros(t / "D1"), {"a": b"A", "b": b"B"})
            self.assertEqual(ficheros(t / "D2"), {"a": b"A", "b": b"B", "extra": b"E"})


# =========================== C. TAMAÑOS (vacío / pequeño / grande) ===========================
GRANDE = os.urandom(20 * 1024 * 1024)


class C_Tamanos(unittest.TestCase):
    CASOS = {"vacio.bin": b"", "pequeno.bin": b"x", "grande.bin": GRANDE}

    def test_C1_copia_y_verificacion_hash_de_vacio_pequeno_grande(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            for n, d in self.CASOS.items():
                w(t / "o" / n, d)
            sync(t, [t / "o"], t / "d", verificar_copia="hash")
            self.assertEqual(ficheros(t / "d"), self.CASOS)

    def test_C2_mover_vacio_pequeno_grande_borra_origen_tras_verificar(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            for n, d in self.CASOS.items():
                w(t / "o" / n, d)
            sync(t, [t / "o"], t / "d", extras=[t / "d2"], modo_mover=True)
            self.assertEqual(ficheros(t / "o"), {})
            self.assertEqual(ficheros(t / "d"), self.CASOS); self.assertEqual(ficheros(t / "d2"), self.CASOS)

    def test_C3_vacios_con_mismo_contenido_no_se_saltan_aunque_este_activa_la_opcion(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "o/__init__.py", b""); w(t / "d/otro.txt", b"")
            sync(t, [t / "o"], t / "d", saltar_mismo_contenido=True)
            self.assertEqual(sorted(ficheros(t / "d")), ["__init__.py", "otro.txt"])

    def test_C4_importar_vacio_pequeno_grande_desde_movil_con_hash(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            m = {"M": {f"/sdcard/DCIM/{n}": (d, 1) for n, d in self.CASOS.items()}}
            c, _ = adb(m)
            r = importar(c, "M", t / "st")
            self.assertEqual((r["copiados"], r["errores"]), (3, 0))
            self.assertEqual(ficheros(t / "st/M/DCIM"), self.CASOS)

    def test_C5_exportar_vacio_pequeno_grande_al_movil(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            for n, d in self.CASOS.items():
                w(t / "L" / n, d)
            m = {"M": {}}; c, _ = adb(m)
            r = AndroidExporter(c, "M", t / "L", "/sdcard/B", NOLOG).iniciar()
            self.assertEqual((r["enviados"], r["errores"]), (3, 0))
            self.assertEqual({p.split("/")[-1]: d for p, (d, _) in m["M"].items()}, self.CASOS)

    def test_C6_espejo_vacio_pequeno_grande_y_cambio_de_vacio_a_contenido(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            for n, d in self.CASOS.items():
                w(t / "o" / n, d, 100)
            MirrorEngine(str(t / "o"), [str(t / "d")], NOLOG).ejecutar()
            self.assertEqual(ficheros(t / "d"), self.CASOS)
            w(t / "o/vacio.bin", b"YA NO VACIO", 200)
            MirrorEngine(str(t / "o"), [str(t / "d")], NOLOG).ejecutar()
            self.assertEqual(ficheros(t / "d")["vacio.bin"], b"YA NO VACIO")

    def _dup(self, tmp, **kw):
        kw.setdefault("incluir_otros", True)
        e = DuplicateEngine(hash_cache=HashCache(Path(tmp) / "h.db"), checkpoint_path=Path(tmp) / "dk.json")
        return e.buscar_duplicados([str(Path(tmp) / "o")], DuplicateOptions(**kw), lambda x: None, lambda a, b: None)

    def test_C7_duplicados_vacios_se_ignoran_por_defecto_en_modo_tamano_y_completo(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "o/v1", b""); w(t / "o/v2", b""); w(t / "o/p1", b"x"); w(t / "o/p2", b"x")
            for modo in ("tamano", "completo"):
                dup, met = self._dup(tmp, modo_criba=modo)
                grupos = sorted(sorted(os.path.basename(n.path) for n in v) for v in dup.values())
                self.assertEqual(grupos, [["p1", "p2"]], modo)

    def test_C8_duplicados_vacios_incluidos_si_se_pide_y_la_criba_los_agrupa_por_tamano_cero(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "o/v1", b""); w(t / "o/v2", b""); w(t / "o/unico", b"x")
            for modo in ("tamano", "completo"):
                dup, _ = self._dup(tmp, modo_criba=modo, incluir_vacios=True)
                grupos = sorted(sorted(os.path.basename(n.path) for n in v) for v in dup.values())
                self.assertEqual(grupos, [["v1", "v2"]], modo)

    def test_C9_vacio_unico_no_forma_grupo_y_vacio_no_se_confunde_con_pequeno(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "o/v1", b""); w(t / "o/p", b"\x00")
            dup, _ = self._dup(tmp, incluir_vacios=True)
            self.assertEqual(dup, {})

    def test_C10_duplicados_grandes_identicos_y_casi_identicos(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); casi = bytearray(GRANDE); casi[len(casi) // 2] ^= 0xFF
            w(t / "o/g1", GRANDE); w(t / "o/g2", GRANDE); w(t / "o/g3", bytes(casi))
            for modo in ("tamano", "completo"):
                dup, _ = self._dup(tmp, modo_criba=modo)
                grupos = sorted(sorted(os.path.basename(n.path) for n in v) for v in dup.values())
                self.assertEqual(grupos, [["g1", "g2"]], modo)

    def test_C11_mascaras_y_vacios_en_duplicados_no_rompen(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp); w(t / "o/a.tmp", b""); w(t / "o/b.tmp", b"")
            dup, _ = self._dup(tmp, incluir_vacios=True, mascara_excluir="*.tmp")
            self.assertEqual(dup, {})


if __name__ == "__main__":
    unittest.main()
