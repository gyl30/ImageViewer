mod backend;

slint::slint! {
    export { Screen, Tile, Entry, Colors, Prompt, Shortcut, Response } from "viewer.slint";
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    backend::run()
}
