//! Thin WASM / DOM layer. Pure logic lives in `crate::game`, placement in `crate::placement`.
//! No `unwrap`, no `expect`; everything fallible uses `Result`. JS interop stays minimal.

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use web_sys::{CanvasRenderingContext2d, Document, HtmlButtonElement, HtmlCanvasElement};

use crate::GameError;
use crate::game::{
    BUFFER_SIZE, COLOR_WHITE, Cell, Color, FIELD_COLS, FIELD_ROWS, GameState, Gem, Selected,
};

const FIELD_FILL_WHITE: &str = "#ffffff";
const FIELD_FILL_BLACK: &str = "#333333";
const GEM_FILL_WHITE: &str = "#f0f0f0";
const GEM_FILL_BLACK: &str = "#111111";
const GEM_FIXED_STROKE: &str = "#00ff00";
const GEM_CONTRAST_STROKE: &str = "#ffbf00";
const GRID_STROKE: &str = "#888888";
const BUFFER_FILL: &str = "#555555";
const BUFFER_STROKE: &str = "#aaaaaa";
const SELECTED_STROKE: &str = "#ff00ff";
const LABEL_FILL: &str = "#ffffff";

struct App {
    document: Document,
    canvas: HtmlCanvasElement,
    ctx: CanvasRenderingContext2d,
    game: RefCell<GameState>,
}

pub(crate) fn start() -> Result<(), JsValue> {
    let window = web_sys::window().ok_or(GameError::NoWindow)?;
    let document = window.document().ok_or(GameError::NoDocument)?;

    let canvas = element_by_id(&document, "game-canvas")?
        .dyn_into::<HtmlCanvasElement>()
        .map_err(|_| GameError::NotCanvas("game-canvas".to_owned()))?;

    let ctx = canvas
        .get_context("2d")
        .map_err(|_| GameError::NoContext)?
        .ok_or(GameError::NoContext)?
        .dyn_into::<CanvasRenderingContext2d>()
        .map_err(|_| GameError::NoContext)?;

    let app = Rc::new(App {
        document: document.clone(),
        canvas,
        ctx,
        game: RefCell::new(GameState::new_shuffled(js_sys::Math::random)),
    });

    wire_ui(&app)?;
    render(&app);
    Ok(())
}

fn wire_ui(app: &Rc<App>) -> Result<(), JsValue> {
    // canvas click
    {
        let app_for_handler = Rc::clone(app);
        let handler =
            Closure::<dyn FnMut(web_sys::MouseEvent)>::new(move |event: web_sys::MouseEvent| {
                on_canvas_click(&app_for_handler, &event);
            });
        app.canvas
            .add_event_listener_with_callback("click", handler.as_ref().unchecked_ref())
            .map_err(|e| GameError::Listener(js_string(&e)))?;
        handler.forget();
    }

    let clear = button(app, "clear")?;
    on_click(&clear, {
        let app = Rc::clone(app);
        move || clear_board(&app)
    })?;

    let random = button(app, "random")?;
    on_click(&random, {
        let app = Rc::clone(app);
        move || random_board(&app)
    })?;

    let reset = button(app, "reset-start")?;
    on_click(&reset, {
        let app = Rc::clone(app);
        move || reset_start(&app)
    })?;

    Ok(())
}

fn on_click(target: &web_sys::EventTarget, handler: impl FnMut() + 'static) -> Result<(), JsValue> {
    let cb = Closure::<dyn FnMut()>::new(handler);
    target
        .add_event_listener_with_callback("click", cb.as_ref().unchecked_ref())
        .map_err(|e| GameError::Listener(js_string(&e)))?;
    cb.forget();
    Ok(())
}

fn button(app: &Rc<App>, id: &str) -> Result<HtmlButtonElement, JsValue> {
    element_by_id(&app.document, id)?
        .dyn_into::<HtmlButtonElement>()
        .map_err(|_| GameError::NotButton(id.to_owned()).into())
}

fn element_by_id(document: &Document, id: &str) -> Result<web_sys::Element, JsValue> {
    document
        .get_element_by_id(id)
        .ok_or_else(|| GameError::ElementNotFound(id.to_owned()).into())
}

// ---------------- actions ----------------

fn clear_board(app: &Rc<App>) {
    app.game.borrow_mut().clear_gems(); // `pub(crate)`
    render(app);
}

fn random_board(app: &Rc<App>) {
    let mut game = app.game.borrow_mut();
    *game = GameState::new_shuffled(js_sys::Math::random);
    drop(game);
    render(app);
}

fn reset_start(app: &Rc<App>) {
    let mut game = app.game.borrow_mut();
    *game = GameState::new_shuffled(js_sys::Math::random);
    drop(game);
    render(app);
}

fn on_canvas_click(app: &Rc<App>, event: &web_sys::MouseEvent) {
    let rect = app.canvas.get_bounding_client_rect();
    let rendered_w = rect.width();
    let rendered_h = rect.height();
    if rendered_w <= 0.0 || rendered_h <= 0.0 {
        return;
    }

    // attribute/canvas size == drawing space; CSS may scale it. Map back to canvas pixels.
    let canvas_w = f64::from(app.canvas.width());
    let canvas_h = f64::from(app.canvas.height());
    let scale_x = canvas_w / rendered_w;
    let scale_y = canvas_h / rendered_h;

    let mouse_x = (f64::from(event.client_x()) - rect.left()) * scale_x;
    let mouse_y = (f64::from(event.client_y()) - rect.top()) * scale_y;
    if mouse_x < 0.0 || mouse_y < 0.0 {
        return;
    }

    let hit = hit_test(mouse_x, mouse_y, canvas_w, canvas_h);
    match hit {
        Some(Hit::Cell { row, col }) => {
            app.game.borrow_mut().handle_cell_click(row, col);
            render(app);
        }
        Some(Hit::Buffer { index }) => {
            app.game.borrow_mut().handle_buffer_click(index);
            render(app);
        }
        None => {}
    }
}

// ---------------- layout + hit testing ----------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hit {
    Cell { row: usize, col: usize },
    Buffer { index: usize },
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Layout {
    pub cell_size: f64,
    pub field_x: f64,
    pub field_y: f64,
    pub buffer_x: f64,
    pub buffer_y: f64,
}

#[must_use]
pub(crate) fn layout(canvas_w: f64, canvas_h: f64) -> Layout {
    let padding = 10.0;
    let label_h = 18.0;
    let cell_size = ((canvas_w - padding * 2.0) / FIELD_COLS as f64)
        .min((canvas_h - padding * 3.0 - label_h) / (FIELD_ROWS as f64 + 1.0))
        .max(1.0);
    let field_x = padding;
    let field_y = padding;
    let buffer_x = padding;
    let buffer_y = field_y + FIELD_ROWS as f64 * cell_size + padding + label_h;
    Layout {
        cell_size,
        field_x,
        field_y,
        buffer_x,
        buffer_y,
    }
}

#[must_use]
pub(crate) fn hit_test(mouse_x: f64, mouse_y: f64, canvas_w: f64, canvas_h: f64) -> Option<Hit> {
    let l = layout(canvas_w, canvas_h);
    let cell = l.cell_size;

    let field_w = FIELD_COLS as f64 * cell;
    let field_h = FIELD_ROWS as f64 * cell;
    if mouse_x >= l.field_x
        && mouse_x < l.field_x + field_w
        && mouse_y >= l.field_y
        && mouse_y < l.field_y + field_h
    {
        let col = ((mouse_x - l.field_x) / cell).floor() as usize;
        let row = ((mouse_y - l.field_y) / cell).floor() as usize;
        if row < FIELD_ROWS && col < FIELD_COLS {
            return Some(Hit::Cell { row, col });
        }
    }

    if mouse_y >= l.buffer_y && mouse_y < l.buffer_y + cell {
        let buffer_total_w = BUFFER_SIZE as f64 * cell;
        if mouse_x >= l.buffer_x && mouse_x < l.buffer_x + buffer_total_w {
            let index = ((mouse_x - l.buffer_x) / cell).floor() as usize;
            if index < BUFFER_SIZE {
                return Some(Hit::Buffer { index });
            }
        }
    }

    None
}

// ---------------- rendering ----------------

fn render(app: &Rc<App>) {
    let canvas_w = f64::from(app.canvas.width());
    let canvas_h = f64::from(app.canvas.height());
    let l = layout(canvas_w, canvas_h);
    let cell = l.cell_size;

    app.ctx.clear_rect(0.0, 0.0, canvas_w, canvas_h);

    let game = app.game.borrow();

    // field
    for (idx, cell_state) in game.cells().iter().enumerate() {
        let row = idx / FIELD_COLS;
        let col = idx % FIELD_COLS;
        let x = l.field_x + col as f64 * cell;
        let y = l.field_y + row as f64 * cell;
        draw_cell(&app.ctx, x, y, cell, *cell_state);
    }

    // buffer
    let buffer_label_y = l.buffer_y - 10.0;
    app.ctx.set_fill_style_str(LABEL_FILL);
    app.ctx.set_font("14px sans-serif");
    let _ = app.ctx.fill_text("Буфер", l.buffer_x, buffer_label_y); // no `unwrap`; rendering text must not panic

    for (i, slot) in game.buffer().iter().enumerate() {
        let x = l.buffer_x + i as f64 * cell;
        let y = l.buffer_y;
        app.ctx.set_fill_style_str(BUFFER_FILL);
        app.ctx.fill_rect(x, y, cell - 2.0, cell - 2.0);
        app.ctx.set_stroke_style_str(BUFFER_STROKE);
        app.ctx.stroke_rect(x, y, cell, cell);
        if let Some(gem) = *slot {
            draw_gem(&app.ctx, x + cell / 2.0, y + cell / 2.0, cell, gem);
        }
    }

    // selection
    if let Some(selected) = game.selected() {
        app.ctx.set_stroke_style_str(SELECTED_STROKE);
        app.ctx.set_line_width(3.0);
        match selected {
            Selected::Field { row, col } => {
                let x = l.field_x + col as f64 * cell;
                let y = l.field_y + row as f64 * cell;
                app.ctx.stroke_rect(x, y, cell, cell);
            }
            Selected::Buffer { index } => {
                let x = l.buffer_x + index as f64 * cell;
                let y = l.buffer_y;
                app.ctx.stroke_rect(x, y, cell, cell);
            }
        }
    }

    // status
    let total = FIELD_COLS * FIELD_ROWS;
    let status = if game.is_solved() {
        "SOLVED".to_owned()
    } else {
        format!("matches: {} / {total}", game.match_count())
    };
    set_text(&app.document, "game-status", &status);
}

fn draw_cell(ctx: &CanvasRenderingContext2d, x: f64, y: f64, cell: f64, cell_state: Cell) {
    let fill = if cell_state.color == COLOR_WHITE {
        FIELD_FILL_WHITE
    } else {
        FIELD_FILL_BLACK
    };
    ctx.set_fill_style_str(fill);
    ctx.fill_rect(x, y, cell - 1.0, cell - 1.0);
    ctx.set_stroke_style_str(GRID_STROKE);
    ctx.stroke_rect(x, y, cell, cell);

    if let Some(gem) = cell_state.gem {
        draw_gem(ctx, x + cell / 2.0, y + cell / 2.0, cell, gem);
    }
}

fn trace_chamfered_square(ctx: &CanvasRenderingContext2d, cx: f64, cy: f64, s: f64, k: f64) {
    // 8-vertex square with four chamfered corners
    ctx.begin_path();
    ctx.move_to(cx - s + k, cy - s);
    ctx.line_to(cx + s - k, cy - s);
    ctx.line_to(cx + s, cy - s + k);
    ctx.line_to(cx + s, cy + s - k);
    ctx.line_to(cx + s - k, cy + s);
    ctx.line_to(cx - s + k, cy + s);
    ctx.line_to(cx - s, cy + s - k);
    ctx.line_to(cx - s, cy - s + k);
    ctx.close_path();
}

fn draw_gem(ctx: &CanvasRenderingContext2d, cx: f64, cy: f64, cell: f64, gem: Gem) {
    // `Diamond` = `chamfered square`/octagon: square corners clipped, 8 vertices.
    let side = cell * 0.75; // square side = 3/4 of cell
    let s = side / 2.0; // half-side
    let k = side * 0.25; // chamfer cut = 1/4 side; straight segment per side = side/2
    let fill = gem_fill(gem.color);

    trace_chamfered_square(ctx, cx, cy, s, k);
    ctx.set_fill_style_str(fill);
    ctx.fill();

    ctx.set_stroke_style_str(GEM_CONTRAST_STROKE);
    ctx.set_line_width(2.0);
    ctx.stroke();

    if gem.fixed {
        // extra `fixed` inset ring; contrasting outer outline stays
        trace_chamfered_square(ctx, cx, cy, s * 0.75, k * 0.75);
        ctx.set_stroke_style_str(GEM_FIXED_STROKE);
        ctx.set_line_width(1.0);
        ctx.stroke();
    }
}

fn gem_fill(color: Color) -> &'static str {
    if color == COLOR_WHITE {
        GEM_FILL_WHITE
    } else {
        GEM_FILL_BLACK
    }
}

fn set_text(document: &Document, id: &str, text: &str) {
    if let Some(el) = document.get_element_by_id(id) {
        el.set_text_content(Some(text));
    }
}

fn js_string(value: &JsValue) -> String {
    value.as_string().unwrap_or_else(|| format!("{value:?}"))
}
