// Jendela desktop hanya untuk mencoba tampilan; aplikasi sebenarnya untuk Android.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    slide_bar_lite_lib::run()
}
