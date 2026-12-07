"""Ventana "Motor avanzado": copia múltiple, verificación, máscaras, espejo
y reglas de duplicados. Solo presentación; la lógica está en
sync_engine / mirror_engine / duplicate_engine / dup_rules."""
from __future__ import annotations

import threading
from tkinter import messagebox

import customtkinter as ctk

from .dup_rules import ReglaInvalida, parsear_reglas, validar_regex
from .mirror_engine import MirrorEngine


class MotorDialog(ctk.CTkToplevel):
    def __init__(self, app) -> None:
        super().__init__(app.root)
        self.app = app
        self.title("Motor avanzado")
        self.geometry("760x780")
        self.motor: MirrorEngine | None = None
        self._build()

    def _build(self) -> None:
        c = self.app.config
        sc = ctk.CTkScrollableFrame(self)
        sc.pack(fill="both", expand=True, padx=8, pady=8)

        ctk.CTkLabel(sc, text="Varios orígenes hacia un destino (orígenes adicionales, uno por línea)",
                     font=("Segoe UI", 12, "bold")).pack(anchor="w", padx=8, pady=(8, 2))
        self.txt_orig_extra = ctk.CTkTextbox(sc, height=50)
        self.txt_orig_extra.pack(fill="x", padx=8)
        self.txt_orig_extra.insert("1.0", c.origenes_extra)
        self.var_mismo = ctk.BooleanVar(value=c.saltar_mismo_contenido)
        ctk.CTkCheckBox(sc, text="No copiar si el destino ya tiene un fichero idéntico (aunque se llame distinto)",
                        variable=self.var_mismo).pack(anchor="w", padx=16, pady=2)
        ctk.CTkLabel(sc, text="Copia múltiple (destinos adicionales, uno por línea)",
                     font=("Segoe UI", 12, "bold")).pack(anchor="w", padx=8, pady=(8, 2))
        self.txt_extra = ctk.CTkTextbox(sc, height=60)
        self.txt_extra.pack(fill="x", padx=8)
        self.txt_extra.insert("1.0", c.destinos_extra)

        f = ctk.CTkFrame(sc)
        f.pack(fill="x", padx=8, pady=6)
        ctk.CTkLabel(f, text="Verificar copia:").pack(side="left", padx=8)
        self.cmb_ver = ctk.CTkComboBox(f, values=["tamano", "hash"], width=100)
        self.cmb_ver.set(c.verificar_copia)
        self.cmb_ver.pack(side="left")
        ctk.CTkLabel(f, text="(hash = SHA-256 origen vs destino, más lento y más seguro)").pack(side="left", padx=8)

        ctk.CTkLabel(sc, text="Máscaras de nombre (globs separados por ';', ej. *.jpg;IMG_*)",
                     font=("Segoe UI", 12, "bold")).pack(anchor="w", padx=8, pady=(10, 2))
        fm = ctk.CTkFrame(sc)
        fm.pack(fill="x", padx=8)
        ctk.CTkLabel(fm, text="Incluir:").grid(row=0, column=0, padx=8, pady=3)
        self.ent_inc = ctk.CTkEntry(fm, width=520)
        self.ent_inc.grid(row=0, column=1)
        self.ent_inc.insert(0, c.mascara_incluir)
        ctk.CTkLabel(fm, text="Excluir:").grid(row=1, column=0, padx=8, pady=3)
        self.ent_exc = ctk.CTkEntry(fm, width=520)
        self.ent_exc.grid(row=1, column=1)
        self.ent_exc.insert(0, c.mascara_excluir)

        ctk.CTkLabel(sc, text="Copia en espejo (origen y destinos de la pestaña principal)",
                     font=("Segoe UI", 12, "bold")).pack(anchor="w", padx=8, pady=(12, 2))
        fe = ctk.CTkFrame(sc)
        fe.pack(fill="x", padx=8)
        self.cmb_cmp = ctk.CTkComboBox(fe, values=["tamano_fecha", "contenido"], width=130)
        self.cmb_cmp.set(c.espejo_comparar)
        self.cmb_cmp.pack(side="left", padx=8, pady=6)
        self.var_borrar = ctk.BooleanVar(value=c.espejo_borrar_sobrantes)
        ctk.CTkCheckBox(fe, text="Quitar del destino lo que no está en el origen "
                                 "(a cuarentena reversible)", variable=self.var_borrar,
                        text_color="#ef9a9a").pack(side="left", padx=8)
        fb = ctk.CTkFrame(sc, fg_color="transparent")
        fb.pack(fill="x", padx=8, pady=4)
        ctk.CTkButton(fb, text="🔍 Simular espejo", width=160, command=lambda: self._espejo(True)).pack(side="left", padx=6)
        ctk.CTkButton(fb, text="🪞 Ejecutar espejo", width=160, fg_color="#1b5e20", hover_color="#2e7d32",
                      command=lambda: self._espejo(False)).pack(side="left", padx=6)

        ctk.CTkLabel(sc, text="Duplicados", font=("Segoe UI", 12, "bold")).pack(anchor="w", padx=8, pady=(12, 2))
        fd = ctk.CTkFrame(sc)
        fd.pack(fill="x", padx=8)
        ctk.CTkLabel(fd, text="Criba previa:").pack(side="left", padx=8, pady=6)
        self.cmb_criba = ctk.CTkComboBox(fd, values=["tamano", "completo"], width=110)
        self.cmb_criba.set(c.dup_modo_criba)
        self.cmb_criba.pack(side="left")
        ctk.CTkLabel(fd, text="(completo = hashear TODOS los ficheros)").pack(side="left", padx=6)
        self.var_parcial = ctk.BooleanVar(value=c.dup_hash_parcial)
        ctk.CTkCheckBox(fd, text="Comparar cabecera y cola antes del hash completo",
                        variable=self.var_parcial).pack(side="left", padx=8)

        self.var_vacios = ctk.BooleanVar(value=c.dup_incluir_vacios)
        ctk.CTkCheckBox(sc, text="Tratar los ficheros vacíos (0 bytes) como duplicados entre sí",
                        variable=self.var_vacios).pack(anchor="w", padx=16, pady=2)
        ctk.CTkLabel(sc, text="Reglas para elegir qué copia se queda (una por línea; las primeras mandan).\n"
                              "Tipos: preferir_ruta: REGEX, evitar_ruta: REGEX, preferir_nombre: REGEX, "
                              "evitar_nombre: REGEX, mas_antiguo, mas_reciente, nombre_mas_corto, "
                              "nombre_mas_largo, ruta_mas_corta, ruta_mas_larga",
                     wraplength=700, justify="left").pack(anchor="w", padx=8, pady=(6, 2))
        self.txt_reglas = ctk.CTkTextbox(sc, height=110)
        self.txt_reglas.pack(fill="x", padx=8)
        self.txt_reglas.insert("1.0", c.dup_reglas)
        fp = ctk.CTkFrame(sc)
        fp.pack(fill="x", padx=8, pady=6)
        ctk.CTkLabel(fp, text="Rutas protegidas (regex, nunca se eliminan):").pack(side="left", padx=8)
        self.ent_prot = ctk.CTkEntry(fp, width=300)
        self.ent_prot.pack(side="left")
        self.ent_prot.insert(0, c.dup_proteger_regex)

        ctk.CTkButton(sc, text="💾 Guardar", width=140, command=self._guardar).pack(pady=8)
        self.txt_log = ctk.CTkTextbox(sc, height=180, state="disabled")
        self.txt_log.pack(fill="x", padx=8, pady=8)

    # ------------------------------------------------------------------
    def _log(self, msg: str, nivel: str = "info") -> None:
        def _do():
            self.txt_log.configure(state="normal")
            self.txt_log.insert("end", msg + "\n")
            self.txt_log.see("end")
            self.txt_log.configure(state="disabled")
        self.after(0, _do)

    def _guardar(self) -> bool:
        try:
            parsear_reglas(self.txt_reglas.get("1.0", "end"))
        except ReglaInvalida as exc:
            messagebox.showerror("Reglas", str(exc), parent=self)
            return False
        err = validar_regex(self.ent_prot.get().strip())
        if err:
            messagebox.showerror("Regex de protección", err, parent=self)
            return False
        c = self.app.config
        c.origenes_extra = self.txt_orig_extra.get("1.0", "end").strip()
        c.saltar_mismo_contenido = bool(self.var_mismo.get())
        c.destinos_extra = self.txt_extra.get("1.0", "end").strip()
        c.verificar_copia = self.cmb_ver.get()
        c.mascara_incluir = self.ent_inc.get().strip()
        c.mascara_excluir = self.ent_exc.get().strip()
        c.espejo_comparar = self.cmb_cmp.get()
        c.espejo_borrar_sobrantes = bool(self.var_borrar.get())
        c.dup_modo_criba = self.cmb_criba.get()
        c.dup_hash_parcial = bool(self.var_parcial.get())
        c.dup_incluir_vacios = bool(self.var_vacios.get())
        c.dup_reglas = self.txt_reglas.get("1.0", "end").strip()
        c.dup_proteger_regex = self.ent_prot.get().strip()
        c.save()
        return True

    def _espejo(self, simular: bool) -> None:
        if not self._guardar():
            return
        c = self.app.config
        origen = self.app.txt_origen.get().strip()
        destinos = [self.app.txt_destino.get().strip()] + [l.strip() for l in c.destinos_extra.splitlines()]
        destinos = [d for d in destinos if d]
        if not simular:
            txt = "Se reflejará el origen en los destinos."
            if c.espejo_borrar_sobrantes:
                txt += "\nLo que sobre en el destino se moverá a la carpeta _espejo_borrados."
            if not messagebox.askyesno("Espejo", txt + "\n¿Continuar?", parent=self):
                return
        self.motor = MirrorEngine(
            origen, destinos, self._log, comparar=c.espejo_comparar,
            borrar_sobrantes=c.espejo_borrar_sobrantes, verificar=c.verificar_copia,
            mascara_incluir=c.mascara_incluir, mascara_excluir=c.mascara_excluir)

        def work():
            plan = self.motor.planificar()
            self._log(f"Plan: {plan.cuenta('copiar')} nuevos, {plan.cuenta('actualizar')} a actualizar, "
                      f"{plan.cuenta('borrar')} a quitar, {plan.iguales} iguales.")
            r = self.motor.ejecutar(plan, dry_run=simular)
            self._log(("Simulación terminada." if simular else
                       f"Fin: {r['copiados']} copiados, {r['actualizados']} actualizados, "
                       f"{r['borrados']} quitados, {r['errores']} errores."))
        threading.Thread(target=work, daemon=True).start()
