// sem janela de console no Windows (release)
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    mozaik_app_lib::run()
}
