//! Pure-vector interactive G9N9N (Chromecast with Google TV) remote widget.
//!
//! Draws the remote geometry with Cairo based on `docs/G9N9N.png`, adapts to
//! GNOME light/dark styles, supports hover/selection/live-press highlighting,
//! and can also render as a non-interactive thumbnail inside device cards.

use std::cell::RefCell;
use std::collections::HashSet;
use std::f64::consts::{FRAC_PI_4, PI};
use std::rc::Rc;

use gtk4::cairo;
use gtk4::prelude::*;
use gtk4::{DrawingArea, EventControllerMotion, GestureClick};
use libadwaita as adw;
use solakey_core::domain::RemoteButton;

/// Logical design canvas dimensions (aspect ratio matches G9N9N.png + side volume rocker).
const CANVAS_W: f64 = 240.0;
const CANVAS_H: f64 = 610.0;

// Body capsule geometry (centered horizontally at X = 112 so right-side volume rocker has room)
const BODY_CX: f64 = 112.0;
const BODY_W: f64 = 176.0;
const BODY_R: f64 = BODY_W / 2.0; // 88.0
const BODY_TOP: f64 = 14.0;
const BODY_BOT: f64 = 596.0;

// D-Pad + OK center
const DPAD_CY: f64 = BODY_TOP + BODY_R; // 102.0 (concentric with top semicircle)
const DPAD_OUTER_R: f64 = 80.0;
const DPAD_INNER_R: f64 = 30.0;

// Two-column main buttons
const COL_L: f64 = BODY_CX - 43.0; // 69.0
const COL_R: f64 = BODY_CX + 43.0; // 155.0
const ROW1_Y: f64 = 226.0; // Back | Voice
const ROW2_Y: f64 = 302.0; // Home | Mute
const ROW3_Y: f64 = 378.0; // YouTube | NETFLIX
const BIG_BTN_R: f64 = 28.0;

// Bottom small buttons & mic LED
const ROW4_Y: f64 = 446.0;
const SMALL_BTN_R: f64 = 17.0;
const LED_Y: f64 = 446.0;

// Side volume rocker on the right edge of the remote body
const VOL_X: f64 = BODY_CX + BODY_R - 1.0; // 199.0
const VOL_W: f64 = 14.0;
const VOL_UP_Y: f64 = 198.0;
const VOL_DOWN_Y: f64 = 250.0;
const VOL_H: f64 = 44.0;

#[derive(Default)]
struct CanvasState {
    selected: Option<RemoteButton>,
    hovered: Option<RemoteButton>,
    pressed: HashSet<RemoteButton>,
    mic_active: bool,
    connected: bool,
    on_select: Option<Rc<dyn Fn(RemoteButton)>>,
    on_visual_change: Option<Rc<dyn Fn()>>,
}

#[derive(Clone)]
pub struct RemoteCanvas {
    pub widget: DrawingArea,
    state: Rc<RefCell<CanvasState>>,
}

impl RemoteCanvas {
    /// Create a new G9N9N vector remote canvas.
    /// Set `interactive = false` for compact read-only previews in device cards.
    pub fn new(interactive: bool) -> Self {
        let state = Rc::new(RefCell::new(CanvasState::default()));
        let widget = DrawingArea::new();
        widget.set_hexpand(false);
        widget.set_vexpand(interactive);

        if interactive {
            widget.set_content_width(250);
            widget.set_content_height(560);
        } else {
            widget.set_content_width(88);
            widget.set_content_height(210);
        }

        // Draw callback
        {
            let state_ref = state.clone();
            widget.set_draw_func(move |_area, cr, width, height| {
                let st = state_ref.borrow();
                draw_remote(cr, width as f64, height as f64, &st, interactive);
            });
        }

        if interactive {
            // Hover tracking
            let motion = EventControllerMotion::new();
            {
                let state_ref = state.clone();
                let area_ref = widget.clone();
                motion.connect_motion(move |_, x, y| {
                    let hit = screen_to_logical(
                        x,
                        y,
                        area_ref.width() as f64,
                        area_ref.height() as f64,
                    )
                    .and_then(|(lx, ly)| hit_test(lx, ly));

                    let changed = {
                        let mut st = state_ref.borrow_mut();
                        if st.hovered != hit {
                            st.hovered = hit;
                            true
                        } else {
                            false
                        }
                    };
                    if changed {
                        area_ref.set_cursor_from_name(if hit.is_some() {
                            Some("pointer")
                        } else {
                            None
                        });
                        area_ref.queue_draw();
                        let cb = state_ref.borrow().on_visual_change.clone();
                        if let Some(cb) = cb {
                            cb();
                        }
                    }
                });
            }
            {
                let state_ref = state.clone();
                let area_ref = widget.clone();
                motion.connect_leave(move |_| {
                    let changed = {
                        let mut st = state_ref.borrow_mut();
                        st.hovered.take().is_some()
                    };
                    if changed {
                        area_ref.set_cursor_from_name(None);
                        area_ref.queue_draw();
                        let cb = state_ref.borrow().on_visual_change.clone();
                        if let Some(cb) = cb {
                            cb();
                        }
                    }
                });
            }
            widget.add_controller(motion);

            // Click selection
            let click = GestureClick::new();
            {
                let state_ref = state.clone();
                let area_ref = widget.clone();
                click.connect_pressed(move |_, _, x, y| {
                    let hit = screen_to_logical(
                        x,
                        y,
                        area_ref.width() as f64,
                        area_ref.height() as f64,
                    )
                    .and_then(|(lx, ly)| hit_test(lx, ly));

                    if let Some(btn) = hit {
                        let cb = {
                            let mut st = state_ref.borrow_mut();
                            st.selected = Some(btn);
                            st.on_select.clone()
                        };
                        area_ref.queue_draw();
                        if let Some(cb) = cb {
                            cb(btn);
                        }
                    }
                });
            }
            widget.add_controller(click);
        }

        // Redraw when system light/dark theme changes
        {
            let area_ref = widget.clone();
            adw::StyleManager::default().connect_dark_notify(move |_| {
                area_ref.queue_draw();
            });
        }

        Self { widget, state }
    }

    pub fn connect_button_selected<F: Fn(RemoteButton) + 'static>(&self, cb: F) {
        self.state.borrow_mut().on_select = Some(Rc::new(cb));
    }

    pub fn connect_visual_change<F: Fn() + 'static>(&self, cb: F) {
        self.state.borrow_mut().on_visual_change = Some(Rc::new(cb));
    }

    pub fn is_highlighted(&self, btn: RemoteButton) -> bool {
        let st = self.state.borrow();
        st.selected == Some(btn) || st.hovered == Some(btn) || st.pressed.contains(&btn)
    }

    /// Return the exact pixel anchor `(x, y)` of `btn` in this widget's local coordinate space,
    /// used by the callout overlay to draw connector lines.
    pub fn button_anchor_in_widget(&self, btn: RemoteButton) -> (f64, f64) {
        let w = self.widget.width() as f64;
        let h = self.widget.height() as f64;
        let (scale, ox, oy) = compute_transform(w, h);
        let (lx, ly) = logical_button_anchor(btn);
        (ox + lx * scale, oy + ly * scale)
    }

    pub fn set_selected(&self, button: Option<RemoteButton>) {
        self.state.borrow_mut().selected = button;
        self.widget.queue_draw();
    }

    pub fn set_button_pressed(&self, button: RemoteButton, pressed: bool) {
        {
            let mut st = self.state.borrow_mut();
            if pressed {
                st.pressed.insert(button);
            } else {
                st.pressed.remove(&button);
            }
        }
        self.widget.queue_draw();
    }

    pub fn set_mic_active(&self, active: bool) {
        self.state.borrow_mut().mic_active = active;
        self.widget.queue_draw();
    }

    pub fn set_connected(&self, connected: bool) {
        self.state.borrow_mut().connected = connected;
        self.widget.queue_draw();
    }
}

fn compute_transform(w: f64, h: f64) -> (f64, f64, f64) {
    let scale = (w / CANVAS_W).min(h / CANVAS_H).max(0.05);
    let ox = (w - CANVAS_W * scale) / 2.0;
    let oy = (h - CANVAS_H * scale) / 2.0;
    (scale, ox, oy)
}

fn logical_button_anchor(btn: RemoteButton) -> (f64, f64) {
    match btn {
        // Left-column anchors (left edge of each physical button)
        RemoteButton::Up => (BODY_CX - 28.0, DPAD_CY - 55.0),
        RemoteButton::Left => (BODY_CX - DPAD_OUTER_R + 4.0, DPAD_CY),
        RemoteButton::Select => (BODY_CX - DPAD_INNER_R + 2.0, DPAD_CY + 14.0),
        RemoteButton::Back => (COL_L - BIG_BTN_R + 2.0, ROW1_Y),
        RemoteButton::Home => (COL_L - BIG_BTN_R + 2.0, ROW2_Y),
        RemoteButton::App1 => (COL_L - BIG_BTN_R + 2.0, ROW3_Y),
        RemoteButton::Power => (COL_L - SMALL_BTN_R + 2.0, ROW4_Y),
        // Right-column anchors (right edge of each physical button)
        RemoteButton::Right => (BODY_CX + DPAD_OUTER_R - 4.0, DPAD_CY),
        RemoteButton::Down => (BODY_CX + 26.0, DPAD_CY + 55.0),
        RemoteButton::Voice => (COL_R + BIG_BTN_R - 2.0, ROW1_Y),
        RemoteButton::VolumeUp => (VOL_X + VOL_W, VOL_UP_Y + VOL_H / 2.0),
        RemoteButton::VolumeDown => (VOL_X + VOL_W, VOL_DOWN_Y + VOL_H / 2.0),
        RemoteButton::Mute => (COL_R + BIG_BTN_R - 2.0, ROW2_Y),
        RemoteButton::App2 => (COL_R + BIG_BTN_R - 2.0, ROW3_Y),
        RemoteButton::Input => (COL_R + SMALL_BTN_R - 2.0, ROW4_Y),
        RemoteButton::Custom(_) => (BODY_CX, BODY_BOT - 30.0),
    }
}

fn screen_to_logical(sx: f64, sy: f64, w: f64, h: f64) -> Option<(f64, f64)> {
    let (scale, ox, oy) = compute_transform(w, h);
    let lx = (sx - ox) / scale;
    let ly = (sy - oy) / scale;
    if (0.0..=CANVAS_W).contains(&lx) && (0.0..=CANVAS_H).contains(&ly) {
        Some((lx, ly))
    } else {
        None
    }
}

fn hit_test(x: f64, y: f64) -> Option<RemoteButton> {
    // 1. D-Pad & Select
    let dx = x - BODY_CX;
    let dy = y - DPAD_CY;
    let dist = (dx * dx + dy * dy).sqrt();
    if dist <= DPAD_INNER_R {
        return Some(RemoteButton::Select);
    }
    if dist <= DPAD_OUTER_R {
        let angle = dy.atan2(dx); // -PI..PI
        return if (-3.0 * FRAC_PI_4..=-FRAC_PI_4).contains(&angle) {
            Some(RemoteButton::Up)
        } else if (FRAC_PI_4..=3.0 * FRAC_PI_4).contains(&angle) {
            Some(RemoteButton::Down)
        } else if (-FRAC_PI_4..=FRAC_PI_4).contains(&angle) {
            Some(RemoteButton::Right)
        } else {
            Some(RemoteButton::Left)
        };
    }

    // 2. Main circular buttons
    let circles = [
        (COL_L, ROW1_Y, BIG_BTN_R, RemoteButton::Back),
        (COL_R, ROW1_Y, BIG_BTN_R, RemoteButton::Voice),
        (COL_L, ROW2_Y, BIG_BTN_R, RemoteButton::Home),
        (COL_R, ROW2_Y, BIG_BTN_R, RemoteButton::Mute),
        (COL_L, ROW3_Y, BIG_BTN_R, RemoteButton::App1),
        (COL_R, ROW3_Y, BIG_BTN_R, RemoteButton::App2),
        (COL_L, ROW4_Y, SMALL_BTN_R, RemoteButton::Power),
        (COL_R, ROW4_Y, SMALL_BTN_R, RemoteButton::Input),
    ];
    for (cx, cy, r, btn) in circles {
        let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
        if d <= r + 2.0 {
            return Some(btn);
        }
    }

    // 3. Side volume rocker buttons
    if (VOL_X - 2.0..=VOL_X + VOL_W + 4.0).contains(&x) {
        if (VOL_UP_Y..=VOL_UP_Y + VOL_H).contains(&y) {
            return Some(RemoteButton::VolumeUp);
        }
        if (VOL_DOWN_Y..=VOL_DOWN_Y + VOL_H).contains(&y) {
            return Some(RemoteButton::VolumeDown);
        }
    }

    None
}

struct Palette {
    body_fill: (f64, f64, f64),
    body_stroke: (f64, f64, f64),
    btn_fill: (f64, f64, f64),
    btn_stroke: (f64, f64, f64),
    icon_fg: (f64, f64, f64),
    accent: (f64, f64, f64),
    hover_tint: (f64, f64, f64, f64),
    shadow: (f64, f64, f64, f64),
}

impl Palette {
    fn current() -> Self {
        if adw::StyleManager::default().is_dark() {
            Self {
                body_fill: (0.20, 0.21, 0.23),
                body_stroke: (0.32, 0.33, 0.36),
                btn_fill: (0.24, 0.25, 0.28),
                btn_stroke: (0.36, 0.37, 0.40),
                icon_fg: (0.86, 0.87, 0.90),
                accent: (0.21, 0.52, 0.89), // GNOME Adwaita Blue
                hover_tint: (0.21, 0.52, 0.89, 0.16),
                shadow: (0.0, 0.0, 0.0, 0.38),
            }
        } else {
            Self {
                body_fill: (0.955, 0.96, 0.972),
                body_stroke: (0.82, 0.84, 0.87),
                btn_fill: (0.985, 0.988, 0.995),
                btn_stroke: (0.78, 0.80, 0.84),
                icon_fg: (0.36, 0.38, 0.42),
                accent: (0.21, 0.52, 0.89),
                hover_tint: (0.21, 0.52, 0.89, 0.14),
                shadow: (0.0, 0.0, 0.0, 0.12),
            }
        }
    }
}

fn draw_remote(cr: &cairo::Context, w: f64, h: f64, st: &CanvasState, interactive: bool) {
    let pal = Palette::current();
    let (scale, ox, oy) = compute_transform(w, h);

    cr.save().ok();
    cr.translate(ox, oy);
    cr.scale(scale, scale);

    // 1. Soft drop shadow behind capsule body
    cr.save().ok();
    cr.translate(0.0, 6.0);
    trace_capsule(cr, BODY_CX - BODY_R, BODY_TOP, BODY_W, BODY_BOT - BODY_TOP);
    cr.set_source_rgba(pal.shadow.0, pal.shadow.1, pal.shadow.2, pal.shadow.3);
    cr.fill().ok();
    cr.restore().ok();

    // 2. Side volume rocker buttons (drawn behind/flush with right body edge)
    draw_side_button(cr, VOL_X, VOL_UP_Y, VOL_W, VOL_H, "+", RemoteButton::VolumeUp, st, &pal, interactive);
    draw_side_button(cr, VOL_X, VOL_DOWN_Y, VOL_W, VOL_H, "−", RemoteButton::VolumeDown, st, &pal, interactive);

    // 3. Main G9N9N capsule body
    trace_capsule(cr, BODY_CX - BODY_R, BODY_TOP, BODY_W, BODY_BOT - BODY_TOP);
    cr.set_source_rgb(pal.body_fill.0, pal.body_fill.1, pal.body_fill.2);
    cr.fill_preserve().ok();
    cr.set_source_rgb(pal.body_stroke.0, pal.body_stroke.1, pal.body_stroke.2);
    cr.set_line_width(1.6);
    cr.stroke().ok();

    // 4. D-Pad ring + 4 directional quadrants + center OK button
    draw_dpad(cr, st, &pal, interactive);

    // 5. Row 1: Back | Voice (black circle with Google Assistant dots)
    draw_circle_btn(cr, COL_L, ROW1_Y, BIG_BTN_R, RemoteButton::Back, false, st, &pal, interactive);
    draw_back_icon(cr, COL_L, ROW1_Y, st, &pal);

    draw_circle_btn(cr, COL_R, ROW1_Y, BIG_BTN_R, RemoteButton::Voice, true, st, &pal, interactive);
    draw_assistant_icon(cr, COL_R, ROW1_Y);

    // 6. Row 2: Home | Mute
    draw_circle_btn(cr, COL_L, ROW2_Y, BIG_BTN_R, RemoteButton::Home, false, st, &pal, interactive);
    draw_home_icon(cr, COL_L, ROW2_Y, st, &pal);

    draw_circle_btn(cr, COL_R, ROW2_Y, BIG_BTN_R, RemoteButton::Mute, false, st, &pal, interactive);
    draw_mute_icon(cr, COL_R, ROW2_Y, st, &pal);

    // 7. Row 3: YouTube (App1) | NETFLIX (App2)
    draw_circle_btn(cr, COL_L, ROW3_Y, BIG_BTN_R, RemoteButton::App1, false, st, &pal, interactive);
    draw_btn_text(cr, COL_L, ROW3_Y, "YouTube", 10.5, RemoteButton::App1, st, &pal);

    draw_circle_btn(cr, COL_R, ROW3_Y, BIG_BTN_R, RemoteButton::App2, false, st, &pal, interactive);
    draw_btn_text(cr, COL_R, ROW3_Y, "NETFLIX", 9.5, RemoteButton::App2, st, &pal);

    // 8. Row 4: Power | Mic LED slot | Input
    draw_circle_btn(cr, COL_L, ROW4_Y, SMALL_BTN_R, RemoteButton::Power, false, st, &pal, interactive);
    draw_power_icon(cr, COL_L, ROW4_Y, st, &pal);

    // Center mic LED / pinhole
    trace_capsule(cr, BODY_CX - 6.0, LED_Y - 2.2, 12.0, 4.4);
    if st.mic_active {
        cr.set_source_rgb(0.18, 0.78, 0.44); // Bright green when mic is actively streaming
    } else if st.connected {
        cr.set_source_rgb(0.25, 0.27, 0.30);
    } else {
        cr.set_source_rgb(0.45, 0.47, 0.50);
    }
    cr.fill().ok();

    draw_circle_btn(cr, COL_R, ROW4_Y, SMALL_BTN_R, RemoteButton::Input, false, st, &pal, interactive);
    draw_input_icon(cr, COL_R, ROW4_Y, st, &pal);

    cr.restore().ok();
}

fn trace_capsule(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64) {
    let r = (w.min(h)) / 2.0;
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}

fn draw_dpad(cr: &cairo::Context, st: &CanvasState, pal: &Palette, interactive: bool) {
    // Outer ring base
    cr.new_sub_path();
    cr.arc(BODY_CX, DPAD_CY, DPAD_OUTER_R, 0.0, 2.0 * PI);
    cr.set_source_rgb(pal.btn_fill.0, pal.btn_fill.1, pal.btn_fill.2);
    cr.fill_preserve().ok();
    cr.set_source_rgb(pal.btn_stroke.0, pal.btn_stroke.1, pal.btn_stroke.2);
    cr.set_line_width(1.3);
    cr.stroke().ok();

    // Four directional sectors
    let sectors = [
        (RemoteButton::Up, -3.0 * FRAC_PI_4, -FRAC_PI_4),
        (RemoteButton::Right, -FRAC_PI_4, FRAC_PI_4),
        (RemoteButton::Down, FRAC_PI_4, 3.0 * FRAC_PI_4),
        (RemoteButton::Left, 3.0 * FRAC_PI_4, 5.0 * FRAC_PI_4),
    ];

    for (btn, a0, a1) in sectors {
        let is_pressed = st.pressed.contains(&btn);
        let is_selected = interactive && st.selected == Some(btn);
        let is_hovered = interactive && st.hovered == Some(btn);

        if is_pressed || is_selected || is_hovered {
            cr.new_sub_path();
            cr.arc(BODY_CX, DPAD_CY, DPAD_OUTER_R - 1.0, a0, a1);
            cr.arc_negative(BODY_CX, DPAD_CY, DPAD_INNER_R + 1.0, a1, a0);
            cr.close_path();
            if is_pressed {
                cr.set_source_rgba(pal.accent.0, pal.accent.1, pal.accent.2, 0.85);
            } else if is_selected {
                cr.set_source_rgba(pal.accent.0, pal.accent.1, pal.accent.2, 0.24);
            } else {
                cr.set_source_rgba(pal.hover_tint.0, pal.hover_tint.1, pal.hover_tint.2, pal.hover_tint.3);
            }
            cr.fill().ok();
        }
    }

    // Subtle directional dots on D-pad ring
    let dots = [
        (BODY_CX, DPAD_CY - 55.0, RemoteButton::Up),
        (BODY_CX, DPAD_CY + 55.0, RemoteButton::Down),
        (BODY_CX - 55.0, DPAD_CY, RemoteButton::Left),
        (BODY_CX + 55.0, DPAD_CY, RemoteButton::Right),
    ];
    for (dx, dy, btn) in dots {
        cr.new_sub_path();
        cr.arc(dx, dy, 2.2, 0.0, 2.0 * PI);
        if st.pressed.contains(&btn) {
            cr.set_source_rgb(1.0, 1.0, 1.0);
        } else {
            cr.set_source_rgba(pal.icon_fg.0, pal.icon_fg.1, pal.icon_fg.2, 0.35);
        }
        cr.fill().ok();
    }

    // Center Select / OK circle
    draw_circle_btn(
        cr,
        BODY_CX,
        DPAD_CY,
        DPAD_INNER_R,
        RemoteButton::Select,
        false,
        st,
        pal,
        interactive,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_circle_btn(
    cr: &cairo::Context,
    cx: f64,
    cy: f64,
    r: f64,
    btn: RemoteButton,
    dark_key: bool,
    st: &CanvasState,
    pal: &Palette,
    interactive: bool,
) {
    let is_pressed = st.pressed.contains(&btn) || (btn == RemoteButton::Voice && st.mic_active);
    let is_selected = interactive && st.selected == Some(btn);
    let is_hovered = interactive && st.hovered == Some(btn);

    cr.new_sub_path();
    cr.arc(cx, cy, r, 0.0, 2.0 * PI);
    if is_pressed {
        cr.set_source_rgb(pal.accent.0, pal.accent.1, pal.accent.2);
    } else if dark_key {
        cr.set_source_rgb(0.08, 0.08, 0.09);
    } else {
        cr.set_source_rgb(pal.btn_fill.0, pal.btn_fill.1, pal.btn_fill.2);
    }
    cr.fill_preserve().ok();

    if !is_pressed && (is_selected || is_hovered) {
        if is_selected {
            cr.set_source_rgba(pal.accent.0, pal.accent.1, pal.accent.2, 0.22);
        } else {
            cr.set_source_rgba(pal.hover_tint.0, pal.hover_tint.1, pal.hover_tint.2, pal.hover_tint.3);
        }
        cr.fill_preserve().ok();
    }

    if is_selected || is_pressed {
        cr.set_source_rgb(pal.accent.0, pal.accent.1, pal.accent.2);
        cr.set_line_width(2.4);
    } else if dark_key {
        cr.set_source_rgb(0.05, 0.05, 0.06);
        cr.set_line_width(1.2);
    } else {
        cr.set_source_rgb(pal.btn_stroke.0, pal.btn_stroke.1, pal.btn_stroke.2);
        cr.set_line_width(1.2);
    }
    cr.stroke().ok();
}

#[allow(clippy::too_many_arguments)]
fn draw_side_button(
    cr: &cairo::Context,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    label: &str,
    btn: RemoteButton,
    st: &CanvasState,
    pal: &Palette,
    interactive: bool,
) {
    let is_pressed = st.pressed.contains(&btn);
    let is_selected = interactive && st.selected == Some(btn);
    let is_hovered = interactive && st.hovered == Some(btn);

    trace_capsule(cr, x - 4.0, y, w + 4.0, h);
    if is_pressed {
        cr.set_source_rgb(pal.accent.0, pal.accent.1, pal.accent.2);
    } else if is_selected {
        cr.set_source_rgba(pal.accent.0, pal.accent.1, pal.accent.2, 0.28);
    } else if is_hovered {
        cr.set_source_rgba(pal.hover_tint.0, pal.hover_tint.1, pal.hover_tint.2, 0.35);
    } else {
        cr.set_source_rgb(pal.btn_fill.0, pal.btn_fill.1, pal.btn_fill.2);
    }
    cr.fill_preserve().ok();

    if is_selected || is_pressed {
        cr.set_source_rgb(pal.accent.0, pal.accent.1, pal.accent.2);
        cr.set_line_width(2.0);
    } else {
        cr.set_source_rgb(pal.body_stroke.0, pal.body_stroke.1, pal.body_stroke.2);
        cr.set_line_width(1.2);
    }
    cr.stroke().ok();

    if interactive {
        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
        cr.set_font_size(11.0);
        if is_pressed {
            cr.set_source_rgb(1.0, 1.0, 1.0);
        } else {
            cr.set_source_rgb(pal.icon_fg.0, pal.icon_fg.1, pal.icon_fg.2);
        }
        if let Ok(ext) = cr.text_extents(label) {
            cr.move_to(
                x + w / 2.0 - ext.width() / 2.0 - ext.x_bearing(),
                y + h / 2.0 - ext.height() / 2.0 - ext.y_bearing(),
            );
            let _ = cr.show_text(label);
        }
    }
}

fn fg_color(btn: RemoteButton, st: &CanvasState, pal: &Palette) -> (f64, f64, f64) {
    if st.pressed.contains(&btn) {
        (1.0, 1.0, 1.0)
    } else {
        pal.icon_fg
    }
}

fn draw_back_icon(cr: &cairo::Context, cx: f64, cy: f64, st: &CanvasState, pal: &Palette) {
    let c = fg_color(RemoteButton::Back, st, pal);
    cr.set_source_rgb(c.0, c.1, c.2);
    cr.set_line_width(2.2);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    cr.move_to(cx + 7.0, cy);
    cr.line_to(cx - 7.0, cy);
    cr.move_to(cx - 1.5, cy - 5.5);
    cr.line_to(cx - 7.0, cy);
    cr.line_to(cx - 1.5, cy + 5.5);
    cr.stroke().ok();
}

fn draw_assistant_icon(cr: &cairo::Context, cx: f64, cy: f64) {
    // Classic 4-dot Google Assistant emblem in crisp white
    cr.set_source_rgb(0.98, 0.98, 0.99);
    let dots = [
        (cx - 5.0, cy - 3.0, 6.2),
        (cx + 6.0, cy + 2.0, 3.2),
        (cx + 6.0, cy + 8.5, 3.6),
        (cx + 11.5, cy - 2.0, 1.8),
    ];
    for (x, y, r) in dots {
        cr.new_sub_path();
        cr.arc(x, y, r, 0.0, 2.0 * PI);
        cr.fill().ok();
    }
}

fn draw_home_icon(cr: &cairo::Context, cx: f64, cy: f64, st: &CanvasState, pal: &Palette) {
    let c = fg_color(RemoteButton::Home, st, pal);
    cr.set_source_rgb(c.0, c.1, c.2);
    cr.new_sub_path();
    cr.move_to(cx, cy - 8.0);
    cr.line_to(cx + 8.0, cy - 1.0);
    cr.line_to(cx + 8.0, cy + 7.5);
    cr.line_to(cx + 2.5, cy + 7.5);
    cr.line_to(cx + 2.5, cy + 2.5);
    cr.line_to(cx - 2.5, cy + 2.5);
    cr.line_to(cx - 2.5, cy + 7.5);
    cr.line_to(cx - 8.0, cy + 7.5);
    cr.line_to(cx - 8.0, cy - 1.0);
    cr.close_path();
    cr.fill().ok();
}

fn draw_mute_icon(cr: &cairo::Context, cx: f64, cy: f64, st: &CanvasState, pal: &Palette) {
    let c = fg_color(RemoteButton::Mute, st, pal);
    cr.set_source_rgb(c.0, c.1, c.2);
    // Speaker body
    cr.new_sub_path();
    cr.move_to(cx - 9.0, cy - 3.0);
    cr.line_to(cx - 5.0, cy - 3.0);
    cr.line_to(cx, cy - 7.5);
    cr.line_to(cx, cy + 7.5);
    cr.line_to(cx - 5.0, cy + 3.0);
    cr.line_to(cx - 9.0, cy + 3.0);
    cr.close_path();
    cr.fill().ok();
    // X mark
    cr.set_line_width(2.0);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.move_to(cx + 4.0, cy - 3.5);
    cr.line_to(cx + 10.0, cy + 3.5);
    cr.move_to(cx + 10.0, cy - 3.5);
    cr.line_to(cx + 4.0, cy + 3.5);
    cr.stroke().ok();
}

#[allow(clippy::too_many_arguments)]
fn draw_btn_text(
    cr: &cairo::Context,
    cx: f64,
    cy: f64,
    text: &str,
    size: f64,
    btn: RemoteButton,
    st: &CanvasState,
    pal: &Palette,
) {
    let c = fg_color(btn, st, pal);
    cr.set_source_rgb(c.0, c.1, c.2);
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    cr.set_font_size(size);
    if let Ok(ext) = cr.text_extents(text) {
        cr.move_to(
            cx - ext.width() / 2.0 - ext.x_bearing(),
            cy - ext.height() / 2.0 - ext.y_bearing(),
        );
        let _ = cr.show_text(text);
        cr.new_path();
    }
}

fn draw_power_icon(cr: &cairo::Context, cx: f64, cy: f64, st: &CanvasState, pal: &Palette) {
    let c = fg_color(RemoteButton::Power, st, pal);
    cr.set_source_rgb(c.0, c.1, c.2);
    cr.set_line_width(1.7);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.new_sub_path();
    cr.arc(cx, cy + 0.5, 5.5, -0.22 * PI, 1.22 * PI);
    cr.stroke().ok();
    cr.move_to(cx, cy - 6.5);
    cr.line_to(cx, cy - 0.5);
    cr.stroke().ok();
}

fn draw_input_icon(cr: &cairo::Context, cx: f64, cy: f64, st: &CanvasState, pal: &Palette) {
    let c = fg_color(RemoteButton::Input, st, pal);
    cr.set_source_rgb(c.0, c.1, c.2);
    cr.set_line_width(1.5);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    // Open box on right
    cr.move_to(cx - 5.0, cy - 3.5);
    cr.line_to(cx - 5.0, cy - 5.5);
    cr.line_to(cx + 6.5, cy - 5.5);
    cr.line_to(cx + 6.5, cy + 5.5);
    cr.line_to(cx - 5.0, cy + 5.5);
    cr.line_to(cx - 5.0, cy + 3.5);
    cr.stroke().ok();
    // Arrow pointing into box
    cr.move_to(cx - 7.5, cy);
    cr.line_to(cx + 2.0, cy);
    cr.move_to(cx - 1.0, cy - 3.0);
    cr.line_to(cx + 2.0, cy);
    cr.line_to(cx - 1.0, cy + 3.0);
    cr.stroke().ok();
}
