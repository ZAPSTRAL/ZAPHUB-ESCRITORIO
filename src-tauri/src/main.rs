// Sin consola negra detrás de la ventana en Windows (solo en la versión final).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    zaphub_lib::run()
}
