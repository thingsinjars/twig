// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Collect CLI args: twig [BASE] [LOCAL] [REMOTE] [MERGED]
    let args: Vec<String> = std::env::args().collect();
    twig_lib::run(args)
}
