//! The Pip-Boy's key while a kill camera plays (docs/design/vats-mode.md §19.2).
//!
//! A press of Menu Mode (B on a controller, Tab on the keyboard) ends the kill camera at
//! once and is used up: neither the press, nor holding it, nor letting it go opens the
//! Pip-Boy, raises its glance or switches its light. The next press opens it as always.
//! While an attack's camera of the classic V.A.T.S. plays, the press is used up as well;
//! that camera and the shots already ordered go on [design: the original ends its kill
//! camera with that key].
//!
//! [`crate::bindings::ControlInput`] holds Menu Mode back while a camera plays, as it does
//! the other controls, so the press is seen here in the buttons themselves, in `PreUpdate`
//! after the binding kinds are worked out (`crate::pad::resolver`) and before any reader.
//! `nvf_play_photo::kill_cam` takes the request ([`KillCamSkip::take`]).

use crate::bindings::{keys_with_pad, on_button, Bindings, Control, ControlInput};
use crate::camera_hooks::KillCamState;
use crate::flashlight::MenuKeyHold;
use crate::pad::binding::PadBinding;
use crate::pad::resolver::PadResolver;
use crate::pad::PadInput;
use crate::PlayState;
use bevy::prelude::*;

/// Real seconds a press still counts for a camera that starts after it: the camera has the
/// view from the frame it starts in, and [`KillCamState`] says so from the next one.
pub const FRESH: f32 = 0.1;

/// A key or button of the player's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Key(KeyCode),
    Mouse(MouseButton),
    Pad(GamepadButton),
}

/// A press that ends the kill camera, and the buttons used up until they are let go.
#[derive(Resource, Debug, Default)]
pub struct KillCamSkip {
    /// Seconds since a press that asks the kill camera to end; it lapses after [`FRESH`].
    asked: Option<f32>,
    spent: Vec<Input>,
}

impl KillCamSkip {
    /// Ask the playing kill camera to end.
    pub fn ask(&mut self) {
        self.asked = Some(0.0);
    }

    /// Whether the player asked for the end of the kill camera; asked once.
    pub fn take(&mut self) -> bool {
        self.asked.take().is_some()
    }

    /// Whether `c` sits on a button that is used up. A screen's own controls read their
    /// buttons themselves.
    pub fn holds(&self, b: &Bindings, c: Control) -> bool {
        if self.spent.is_empty() || crate::bindings::mode_group(c).is_some() {
            return false;
        }
        let keys = b.get(c);
        self.spent.iter().any(|i| match *i {
            Input::Key(k) => keys.key == Some(k),
            Input::Mouse(m) => keys.mouse == Some(m),
            Input::Pad(p) => on_button(b.pad_binding(c), p),
        })
    }

    /// Whether `button` of a controller is used up.
    pub fn used_up(&self, button: GamepadButton) -> bool {
        self.spent.contains(&Input::Pad(button))
    }
}

/// What the player's buttons say this frame about the Pip-Boy's key.
#[derive(Debug, Default)]
pub(crate) struct Seen {
    /// The buttons that would open the Pip-Boy: which, down, gone down this frame.
    menu: Vec<(Input, bool, bool)>,
    /// Used-up buttons that are down still, or came up this frame.
    still: Vec<Input>,
    /// A push of the stick that is bound to Menu Mode.
    stick: bool,
    /// The game has the keys: no menu, pause, text field, live tool or free camera.
    ours: bool,
}

impl ControlInput<'_, '_> {
    /// `i`: down, gone down this frame, come up this frame, whatever the scripts or a mod
    /// closed. A key counts while the keyboard works the controls, or beside a controller.
    fn raw(&self, i: Input) -> (bool, bool, bool) {
        match i {
            Input::Key(k) if self.controller() => (self.keys.physical_pressed(k), self.keys.physical_just_pressed(k), self.keys.physical_just_released(k)),
            Input::Key(k) => (self.keys.pressed(k), self.keys.just_pressed(k), self.keys.just_released(k)),
            Input::Mouse(m) if self.controller() => (self.mouse.physical_pressed(m), self.mouse.physical_just_pressed(m), self.mouse.physical_just_released(m)),
            Input::Mouse(m) => (self.mouse.pressed(m), self.mouse.just_pressed(m), self.mouse.just_released(m)),
            Input::Pad(b) => {
                let any = |f: &dyn Fn(&crate::pad::device::ActionPad) -> bool| self.pads.iter_without_script_block().any(|g| f(&g));
                (any(&|g| g.pressed(b)), any(&|g| g.just_pressed(b)), any(&|g| g.just_released(b)))
            }
        }
    }

    /// The buttons that open the Pip-Boy now: Menu Mode's, and on a controller B where the
    /// glance sits on it. A combo's button counts while its modifier is down.
    fn menu_inputs(&self) -> Vec<Input> {
        let mut out = Vec::new();
        if !self.controller() || keys_with_pad() {
            let b = self.bindings.get(Control::MenuMode);
            out.extend(b.key.map(Input::Key));
            out.extend(b.mouse.map(Input::Mouse));
        }
        if self.controller() {
            match self.bindings.pad_binding(Control::MenuMode) {
                Some(PadBinding::Press(PadInput::Button(b)) | PadBinding::Hold(b) | PadBinding::Double(b)) => out.push(Input::Pad(b)),
                Some(PadBinding::Combo { modifier, button }) if self.raw(Input::Pad(modifier)).0 => out.push(Input::Pad(button)),
                _ => {}
            }
            let b = Input::Pad(GamepadButton::East);
            if !out.contains(&b) && on_button(self.bindings.pad_binding(Control::PipBoyGlance), GamepadButton::East) {
                out.push(b);
            }
        }
        out
    }
}

/// Read the buttons; [`watch`] acts on them (apart, as [`ControlInput`] itself reads
/// [`KillCamSkip`]).
pub(crate) fn see(input: ControlInput, state: Option<Res<State<PlayState>>>, paused: Option<Res<crate::pause::Paused>>, modals: Option<Res<crate::codemod_hooks::CodemodModalHooks>>) -> Seen {
    let menu = input.menu_inputs().into_iter().map(|i| {
        let (down, new, _) = input.raw(i);
        (i, down, new)
    });
    let still = input.skip.as_ref().map_or_else(Vec::new, |s| {
        s.spent.iter().copied().filter(|&i| {
            let (down, _, up) = input.raw(i);
            down || up
        }).collect()
    });
    let stick = match input.bindings.pad_binding(Control::MenuMode) {
        Some(PadBinding::Press(PadInput::Stick(d))) if input.controller() => input.stick_buttons().is_some_and(|s| s.just_pressed(d)),
        _ => false,
    };
    Seen {
        menu: menu.collect(),
        still,
        stick,
        ours: state.is_some_and(|s| *s.get() == PlayState::Playing) && !paused.is_some_and(|p| p.0) && !modals.is_some_and(|m| m.any_open()) && !input.suppressed(),
    }
}

/// Note a press made while a camera plays and use it up.
pub(crate) fn watch(
    In(seen): In<Seen>,
    cam: Option<Res<KillCamState>>,
    time: Res<Time<Real>>,
    mut skip: ResMut<KillCamSkip>,
    mut hold: Option<ResMut<MenuKeyHold>>,
    mut resolver: Option<ResMut<PadResolver>>,
    mut was: Local<bool>,
) {
    if skip.spent != seen.still {
        skip.spent = seen.still;
    }
    let active = cam.as_ref().is_some_and(|c| c.has_view());
    let started = active && !std::mem::replace(&mut *was, active);
    if !active {
        if skip.asked.is_some() {
            skip.asked = None;
        }
        return;
    }
    if let Some(t) = skip.asked {
        let t = t + time.delta_secs();
        skip.asked = (t <= FRESH).then_some(t);
    }
    if !seen.ours {
        return;
    }
    // A press the camera's start found still undecided: a tap not let go yet, a double
    // tap's first half.
    let mut waiting: Option<f32> = None;
    if let Some(h) = hold.as_mut().filter(|h| h.waiting().is_some()) {
        waiting = h.waiting();
        h.consume();
    }
    // Or one let go in this very frame, which the resolver has just given out.
    let given = resolver.as_ref().is_some_and(|r| [Control::MenuMode, Control::PipBoyGlance].iter().any(|&c| r.get(c).is_some_and(|v| v.just_pressed())));
    let mut new = seen.stick;
    for (i, down, just) in seen.menu {
        new |= just;
        let mut late = false;
        if let (Input::Pad(b), Some(r)) = (i, resolver.as_mut()) {
            late = given && !down;
            if let Some(t) = r.bypass_change_detection().use_up(b).or(late.then_some(0.0)) {
                waiting = Some(waiting.map_or(t, |w| w.min(t)));
            }
        }
        if (down || late) && !skip.spent.contains(&i) {
            skip.spent.push(i);
        }
    }
    let fresh = waiting.filter(|t| started && *t <= FRESH);
    if new || fresh.is_some() {
        skip.asked = Some(if new { 0.0 } else { fresh.unwrap_or(0.0) });
        info!("kill camera: the Pip-Boy's key, used up{}", if cam.is_some_and(|c| c.kill_playing()) { "; the camera ends" } else { " (an attack's camera goes on)" });
    }
}

/// The systems and what they keep, for `crate::pad::PadPlugin`.
pub(crate) fn add(app: &mut App) {
    app.init_resource::<KillCamSkip>().add_systems(
        PreUpdate,
        see.pipe(watch)
            .after(crate::pad::resolver::resolve)
            .after(crate::pad::update_stick_buttons)
            .after(crate::pad::device::automatic)
            .after(crate::bindings::settle_ask_hold)
            .after(crate::bindings::step_key_taps)
            .run_if(resource_exists::<Bindings>),
    );
}

#[cfg(test)]
mod tests;
