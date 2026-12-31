use super::*;
use crate::bindings::InputDevice;
use crate::flashlight::{menu_key, Flashlight, HOLD_SECONDS};
use crate::menu::OpenInventory;
use crate::pad::device::tests::{control_button, playing_app};
use GamepadButton::{East, LeftTrigger};

/// What the readers of a frame saw: Pip-Boys asked for, glances, presses of Quick Save and
/// of Wait.
#[derive(Resource, Default, Debug, PartialEq, Eq, Clone, Copy)]
struct Read {
    opens: usize,
    glances: usize,
    saves: usize,
    waits: usize,
}

fn read(input: ControlInput, mut opens: MessageReader<OpenInventory>, mut r: ResMut<Read>) {
    r.opens += opens.read().count();
    r.glances += usize::from(input.just_pressed(Control::PipBoyGlance));
    r.saves += usize::from(input.just_pressed(Control::QuickSave));
    r.waits += usize::from(input.just_pressed(Control::Rest));
}

struct Game {
    app: App,
    pad: Entity,
    device: InputDevice,
}

impl Game {
    /// The input as the game reads it, from the raw buttons to the Pip-Boy's key (50 ms
    /// frames).
    fn new(device: InputDevice) -> Game {
        let (mut app, pad) = playing_app(device);
        app.world_mut().resource_mut::<Bindings>().automatic_input_switching = false;
        app.init_resource::<PadResolver>()
            .init_resource::<KillCamState>()
            .init_resource::<crate::control::ControlLocks>()
            .init_resource::<Flashlight>()
            .init_resource::<MenuKeyHold>()
            .init_resource::<Read>()
            .add_message::<OpenInventory>()
            .add_systems(PreUpdate, crate::pad::resolver::resolve.after(crate::pad::device::automatic))
            .add_plugins(add)
            .add_systems(Update, (menu_key, read).chain().after(crate::control::read_controls));
        app.update();
        app.update();
        Game { app, pad, device }
    }

    fn bound(c: Control, p: PadBinding) -> Game {
        let mut g = Game::new(InputDevice::Controller);
        g.app.world_mut().resource_mut::<Bindings>().set_pad_binding(c, Some(p));
        g.app.update();
        g
    }

    /// The camera as `kill_cam::update` leaves it at the end of a frame.
    fn camera(&mut self, state: KillCamState) {
        self.app.insert_resource(state);
    }

    fn key(&mut self, down: bool) {
        control_button(&mut self.app, self.pad, self.device, Control::MenuMode, down);
    }

    fn button(&mut self, b: GamepadButton, down: bool) {
        use bevy::input::gamepad::{RawGamepadButtonChangedEvent, RawGamepadEvent};
        self.app.world_mut().write_message(RawGamepadEvent::Button(RawGamepadButtonChangedEvent::new(self.pad, b, if down { 1.0 } else { 0.0 })));
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.app.update();
        }
    }

    fn taken(&mut self) -> bool {
        self.app.world_mut().resource_mut::<KillCamSkip>().take()
    }

    fn read(&self) -> Read {
        *self.app.world().resource::<Read>()
    }

    fn light(&self) -> bool {
        self.app.world().resource::<Flashlight>().on
    }

    /// Nothing came of the press: no Pip-Boy, no glance, no light.
    fn nothing(&self, what: &str) {
        assert_eq!(self.read(), Read::default(), "{what}");
        assert!(!self.light(), "{what}: the light");
    }
}

const BOTH: [InputDevice; 2] = [InputDevice::KeyboardMouse, InputDevice::Controller];
/// Frames past the hold of the light and past every window of a tap.
const LONG: usize = (HOLD_SECONDS / 0.05) as usize + 12;

fn kill() -> KillCamState {
    KillCamState::test_with_kill_show()
}

#[test]
fn the_key_ends_the_kill_camera_and_opens_nothing_until_pressed_again() {
    for device in BOTH {
        for held in [1, LONG] {
            let mut g = Game::new(device);
            g.camera(kill());
            g.frames(4);
            assert!(!g.taken(), "{device:?}: nobody asked");
            g.key(true);
            g.frames(1);
            assert!(g.taken(), "{device:?}: the press asks");
            assert!(!g.taken(), "{device:?}: once");
            // The camera is over; the key is still down for a while, then let go.
            g.camera(KillCamState::default());
            g.frames(held);
            g.key(false);
            g.frames(LONG);
            g.nothing(&format!("{device:?}, held {held} frames"));
            g.key(true);
            g.frames(1);
            g.key(false);
            g.frames(LONG);
            assert_eq!(g.read(), Read { opens: 1, ..Read::default() }, "{device:?}: the next press opens it");
        }
    }
}

#[test]
fn a_press_on_the_first_frame_of_the_camera_counts() {
    for device in BOTH {
        // The camera starts in the frame of the press, after the controls were read: the
        // state says so from the next frame on.
        for up_at_once in [false, true] {
            let mut g = Game::new(device);
            g.key(true);
            g.frames(1);
            g.camera(kill());
            if up_at_once {
                g.key(false);
            }
            g.frames(1);
            assert!(g.taken(), "{device:?}: it asks");
            g.camera(KillCamState::default());
            g.frames(2);
            g.key(false);
            g.frames(LONG);
            g.nothing(&format!("{device:?}, let go at once {up_at_once}"));
        }
        // A key long down for the light when the camera starts asks nothing, and is used up.
        let mut g = Game::new(device);
        g.key(true);
        g.frames(6);
        g.camera(kill());
        g.frames(LONG);
        assert!(!g.taken(), "{device:?}: pressed for something else");
        g.camera(KillCamState::default());
        g.key(false);
        g.frames(LONG);
        g.nothing(&format!("{device:?}, down before the camera"));
    }
}

#[test]
fn a_press_on_the_last_frame_is_used_up_and_ends_no_later_camera() {
    for device in BOTH {
        let mut g = Game::new(device);
        g.camera(kill());
        g.frames(3);
        g.key(true);
        g.frames(1);
        // The camera came to its own end in this frame; nobody took the request.
        g.camera(KillCamState::default());
        g.frames(1);
        g.key(false);
        g.frames(LONG);
        g.nothing(&format!("{device:?}"));
        g.camera(kill());
        g.frames(1);
        assert!(!g.taken(), "{device:?}: a later camera plays");
        // Nor does a request nobody took outlast its moment.
        g.app.world_mut().resource_mut::<KillCamSkip>().ask();
        g.frames(4);
        assert!(!g.taken(), "{device:?}: it lapsed");
    }
}

#[test]
fn an_attacks_camera_uses_the_press_up_and_goes_on() {
    let between = KillCamState { lingering: true, ..KillCamState::default() };
    for device in BOTH {
        for state in [KillCamState::test_with_attack_show(), between] {
            let mut g = Game::new(device);
            g.camera(state);
            g.frames(2);
            g.key(true);
            g.frames(1);
            g.camera(KillCamState::default());
            g.frames(2);
            g.key(false);
            g.frames(LONG);
            g.nothing(&format!("{device:?}"));
        }
        // Pressed in the attack's last frame, the kill's camera that takes over ends.
        let mut g = Game::new(device);
        g.camera(KillCamState::test_with_attack_show());
        g.frames(2);
        g.key(true);
        g.frames(1);
        g.camera(kill());
        g.frames(1);
        assert!(g.taken(), "{device:?}");
    }
}

#[test]
fn holds_double_taps_and_combos_of_the_key_open_nothing_late() {
    for (name, binding, modifier) in [
        ("hold", PadBinding::Hold(East), None),
        ("double tap", PadBinding::Double(East), None),
        ("combo", PadBinding::Combo { modifier: LeftTrigger, button: East }, Some(LeftTrigger)),
    ] {
        for held in [1, LONG] {
            let mut g = Game::bound(Control::MenuMode, binding);
            g.camera(kill());
            if let Some(m) = modifier {
                g.button(m, true);
                g.frames(4);
            }
            g.button(East, true);
            g.frames(1);
            assert!(g.taken(), "{name}: the press asks");
            g.camera(KillCamState::default());
            g.frames(held);
            g.button(East, false);
            g.frames(2);
            if let Some(m) = modifier {
                g.button(m, false);
            }
            g.frames(LONG);
            g.nothing(&format!("{name}, held {held} frames"));
        }
    }
    // A combo's button alone is not the Pip-Boy's key.
    let mut g = Game::bound(Control::MenuMode, PadBinding::Combo { modifier: LeftTrigger, button: East });
    g.app.world_mut().resource_mut::<Bindings>().set_pad_binding(Control::PipBoyGlance, None);
    g.camera(kill());
    g.frames(2);
    g.button(East, true);
    g.frames(1);
    assert!(!g.taken());
}

#[test]
fn the_glance_on_b_is_the_key_too() {
    for binding in [PadBinding::Press(PadInput::Button(East)), PadBinding::Hold(East), PadBinding::Double(East)] {
        let mut g = Game::bound(Control::PipBoyGlance, binding);
        g.app.world_mut().resource_mut::<Bindings>().set_pad_binding(Control::MenuMode, Some(PadBinding::Press(PadInput::Button(GamepadButton::Select))));
        g.frames(1);
        g.camera(kill());
        g.frames(2);
        g.button(East, true);
        g.frames(1);
        assert!(g.taken(), "{binding:?}: the press asks");
        g.camera(KillCamState::default());
        g.frames(LONG);
        g.button(East, false);
        g.frames(LONG);
        g.nothing(&format!("{binding:?}"));
    }
}

#[test]
fn saving_and_waiting_stay_and_a_paused_game_asks_nothing() {
    let mut g = Game::new(InputDevice::KeyboardMouse);
    g.camera(kill());
    g.frames(2);
    for c in [Control::QuickSave, Control::Rest] {
        control_button(&mut g.app, g.pad, g.device, c, true);
    }
    g.frames(1);
    assert_eq!(g.read(), Read { saves: 1, waits: 1, ..Read::default() });
    assert!(!g.taken());
    // The key belongs to the pause menu while that is up.
    g.app.world_mut().resource_mut::<crate::pause::Paused>().0 = true;
    g.key(true);
    g.frames(1);
    assert!(!g.taken());
    // Without a camera nothing is asked and nothing is used up.
    let mut g = Game::new(InputDevice::KeyboardMouse);
    g.key(true);
    g.frames(1);
    assert!(!g.taken() && !g.app.world().resource::<KillCamSkip>().holds(g.app.world().resource::<Bindings>(), Control::MenuMode));
}
