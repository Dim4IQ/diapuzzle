//! Diamond Puzzle (`diapuzzle`) — pure core + thin WASM layer.
//!
//! No `unwrap`; exported WASM functions use `Result`. `thiserror`, `wasm32`, `Trunk`.

pub mod game;
pub mod placement;
pub mod wasm;

pub use game::GameState;

use wasm_bindgen::prelude::*;

#[derive(Debug, thiserror::Error)]
pub enum GameError {
    #[error("no global `window`")]
    NoWindow,
    #[error("no `document`")]
    NoDocument,
    #[error("element `#{0}` not found")]
    ElementNotFound(String),
    #[error("element `#{0}` is not an `HtmlCanvasElement`")]
    NotCanvas(String),
    #[error("element `#{0}` is not an `HtmlButtonElement`")]
    NotButton(String),
    #[error("canvas 2d context unavailable")]
    NoContext,
    #[error("event listener registration failed: {0}")]
    Listener(String),
}

impl From<GameError> for JsValue {
    fn from(err: GameError) -> Self {
        JsValue::from_str(&err.to_string())
    }
}

#[wasm_bindgen(start)]
pub fn main() -> Result<(), JsValue> {
    console_error_panic_hook::set_once();
    wasm::start()
}
