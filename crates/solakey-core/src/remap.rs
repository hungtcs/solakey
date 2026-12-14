//! Platform-agnostic button remapping state machine (click, long-press, hold).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::domain::{Action, ButtonBinding, DictationSubmitMode, KeyCombo, Profile, RemoteButton};

/// Concrete effect requested by the remapper state machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemapEffect {
    TapKey(KeyCombo),
    PressKey(KeyCombo),
    ReleaseKey(KeyCombo),
    OpenMic,
    CloseMic,
    ToggleMic,
    StartDictation(DictationSubmitMode),
    StopDictation,
    SwitchProfile,
    LaunchApp { app_id: String, display_name: String },
    RunCommand { program: String, args: Vec<String> },
}

#[derive(Debug, Clone)]
enum ActiveHold {
    Key(KeyCombo),
    Voice { also_hold: Option<KeyCombo> },
    Dictate,
}

const REPEAT_INITIAL_DELAY: Duration = Duration::from_millis(380);
const REPEAT_INTERVAL: Duration = Duration::from_millis(55);

#[derive(Debug, Clone)]
struct PressedState {
    pressed_at: Instant,
    long_press_fired: bool,
    hold: Option<ActiveHold>,
    repeat_combo: Option<KeyCombo>,
    next_repeat_at: Option<Instant>,
}

/// Tracks button press/release timing and produces `RemapEffect`s.
pub struct ButtonRemapper {
    long_press_threshold: Duration,
    pressed: HashMap<RemoteButton, PressedState>,
}

impl ButtonRemapper {
    pub fn new(long_press_threshold: Duration) -> Self {
        Self {
            long_press_threshold,
            pressed: HashMap::new(),
        }
    }

    pub fn set_long_press_threshold(&mut self, threshold: Duration) {
        self.long_press_threshold = threshold;
    }

    pub fn on_press(
        &mut self,
        button: RemoteButton,
        profile: &Profile,
        now: Instant,
    ) -> Vec<RemapEffect> {
        // Ignore duplicate press events if already pressed.
        if self.pressed.contains_key(&button) {
            return Vec::new();
        }

        let Some(binding) = profile.get_binding(button) else {
            return Vec::new();
        };

        let mut effects = Vec::new();
        let mut hold = None;
        let mut repeat_combo = None;
        let mut next_repeat_at = None;

        // Hold-type actions take effect immediately on press.
        match &binding.click {
            Action::HoldKey { combo } => {
                effects.push(RemapEffect::PressKey(combo.clone()));
                hold = Some(ActiveHold::Key(combo.clone()));
            }
            Action::VoiceHold { also_hold } => {
                effects.push(RemapEffect::OpenMic);
                if let Some(combo) = also_hold {
                    effects.push(RemapEffect::PressKey(combo.clone()));
                }
                hold = Some(ActiveHold::Voice {
                    also_hold: also_hold.clone(),
                });
            }
            Action::VoiceDictate { submit } => {
                effects.push(RemapEffect::StartDictation(submit.clone()));
                hold = Some(ActiveHold::Dictate);
            }
            Action::TapKey { combo } if binding.long_press.is_none() => {
                // No long-press configured -> fire immediately AND enable keyboard-style auto-repeat while held!
                effects.push(RemapEffect::TapKey(combo.clone()));
                repeat_combo = Some(combo.clone());
                next_repeat_at = Some(now + REPEAT_INITIAL_DELAY);
            }
            _ if binding.long_press.is_none() => {
                // No long-press configured -> fire click action immediately for zero latency!
                Self::push_instant_action(&binding.click, &mut effects);
            }
            _ => {
                // Has a long_press binding -> wait for either threshold or release.
            }
        }

        self.pressed.insert(
            button,
            PressedState {
                pressed_at: now,
                long_press_fired: false,
                hold,
                repeat_combo,
                next_repeat_at,
            },
        );

        effects
    }

    pub fn on_release(
        &mut self,
        button: RemoteButton,
        profile: &Profile,
        now: Instant,
    ) -> Vec<RemapEffect> {
        let Some(state) = self.pressed.remove(&button) else {
            return Vec::new();
        };

        let mut effects = Vec::new();

        if let Some(hold) = state.hold {
            match hold {
                ActiveHold::Key(combo) => effects.push(RemapEffect::ReleaseKey(combo)),
                ActiveHold::Voice { also_hold } => {
                    if let Some(combo) = also_hold {
                        effects.push(RemapEffect::ReleaseKey(combo));
                    }
                    effects.push(RemapEffect::CloseMic);
                }
                ActiveHold::Dictate => {
                    effects.push(RemapEffect::StopDictation);
                }
            }
            return effects;
        }

        let Some(binding) = profile.get_binding(button) else {
            return effects;
        };

        if binding.long_press.is_some() && !state.long_press_fired {
            if now.duration_since(state.pressed_at) >= self.long_press_threshold {
                if let Some(lp) = &binding.long_press {
                    Self::push_instant_action(lp, &mut effects);
                }
            } else {
                Self::push_instant_action(&binding.click, &mut effects);
            }
        }

        effects
    }

    /// Periodic tick for long-press firing and keyboard-style auto-repeat on held TapKey buttons.
    pub fn tick(&mut self, profile: &Profile, now: Instant) -> Vec<(RemoteButton, RemapEffect)> {
        let mut out = Vec::new();
        for (&button, state) in self.pressed.iter_mut() {
            if state.hold.is_some() {
                continue;
            }
            // Keyboard-style auto-repeat for TapKey when no long_press is configured
            if let (Some(combo), Some(next_at)) = (&state.repeat_combo, state.next_repeat_at) {
                if now >= next_at {
                    out.push((button, RemapEffect::TapKey(combo.clone())));
                    state.next_repeat_at = Some(now + REPEAT_INTERVAL);
                }
                continue;
            }
            if state.long_press_fired {
                continue;
            }
            if now.duration_since(state.pressed_at) >= self.long_press_threshold {
                if let Some(ButtonBinding {
                    long_press: Some(lp),
                    ..
                }) = profile.get_binding(button)
                {
                    state.long_press_fired = true;
                    let mut effs = Vec::new();
                    Self::push_instant_action(lp, &mut effs);
                    for e in effs {
                        out.push((button, e));
                    }
                }
            }
        }
        out
    }

    /// Force-release all currently held keys/mic (e.g. on disconnect, profile switch, or shutdown)
    /// to prevent stuck modifiers in the OS.
    pub fn release_all(&mut self) -> Vec<RemapEffect> {
        let mut effects = Vec::new();
        for (_button, state) in self.pressed.drain() {
            if let Some(hold) = state.hold {
                match hold {
                    ActiveHold::Key(combo) => effects.push(RemapEffect::ReleaseKey(combo)),
                    ActiveHold::Voice { also_hold } => {
                        if let Some(combo) = also_hold {
                            effects.push(RemapEffect::ReleaseKey(combo));
                        }
                        effects.push(RemapEffect::CloseMic);
                    }
                    ActiveHold::Dictate => {
                        effects.push(RemapEffect::StopDictation);
                    }
                }
            }
        }
        effects
    }

    fn push_instant_action(action: &Action, effects: &mut Vec<RemapEffect>) {
        match action {
            Action::None => {}
            Action::TapKey { combo } => effects.push(RemapEffect::TapKey(combo.clone())),
            Action::HoldKey { combo } => effects.push(RemapEffect::TapKey(combo.clone())),
            Action::VoiceHold { .. } => effects.push(RemapEffect::ToggleMic),
            Action::VoiceToggle => effects.push(RemapEffect::ToggleMic),
            Action::VoiceDictate { submit } => {
                effects.push(RemapEffect::StartDictation(submit.clone()));
            }
            Action::SwitchProfile => effects.push(RemapEffect::SwitchProfile),
            Action::LaunchApp {
                app_id,
                display_name,
            } => effects.push(RemapEffect::LaunchApp {
                app_id: app_id.clone(),
                display_name: display_name.clone(),
            }),
            Action::RunCommand { program, args } => effects.push(RemapEffect::RunCommand {
                program: program.clone(),
                args: args.clone(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{AppConfig, LogicalKey};

    #[test]
    fn immediate_click_when_no_long_press() {
        let cfg = AppConfig::default();
        let profile = cfg.current_profile().unwrap();
        let mut remapper = ButtonRemapper::new(Duration::from_millis(450));
        let t0 = Instant::now();

        let effs = remapper.on_press(RemoteButton::Up, profile, t0);
        assert_eq!(effs, vec![RemapEffect::TapKey(KeyCombo::single(LogicalKey::Up))]);

        let rel = remapper.on_release(RemoteButton::Up, profile, t0 + Duration::from_millis(80));
        assert!(rel.is_empty());
    }

    #[test]
    fn click_vs_long_press_on_back_button() {
        let cfg = AppConfig::default();
        let profile = cfg.current_profile().unwrap();
        let mut remapper = ButtonRemapper::new(Duration::from_millis(450));
        let t0 = Instant::now();

        // Short click -> Esc on release
        assert!(remapper.on_press(RemoteButton::Back, profile, t0).is_empty());
        let short = remapper.on_release(RemoteButton::Back, profile, t0 + Duration::from_millis(120));
        assert_eq!(short, vec![RemapEffect::TapKey(KeyCombo::single(LogicalKey::Esc))]);

        // Long press -> Ctrl+C on tick, nothing on release
        let t1 = t0 + Duration::from_secs(1);
        assert!(remapper.on_press(RemoteButton::Back, profile, t1).is_empty());
        let ticked = remapper.tick(profile, t1 + Duration::from_millis(500));
        assert_eq!(
            ticked,
            vec![(
                RemoteButton::Back,
                RemapEffect::TapKey(KeyCombo::new(vec![LogicalKey::LeftCtrl, LogicalKey::C]))
            )]
        );
        assert!(remapper.on_release(RemoteButton::Back, profile, t1 + Duration::from_millis(600)).is_empty());
    }

    #[test]
    fn release_all_clears_held_keys_and_voice() {
        let mut profile = Profile {
            name: "Test".into(),
            bindings: Default::default(),
        };
        profile.set_binding(
            RemoteButton::App1,
            ButtonBinding::click_only(Action::HoldKey {
                combo: KeyCombo::new(vec![LogicalKey::LeftCtrl, LogicalKey::Space]),
            }),
        );
        profile.set_binding(
            RemoteButton::Voice,
            ButtonBinding::click_only(Action::VoiceHold {
                also_hold: Some(KeyCombo::single(LogicalKey::RightAlt)),
            }),
        );

        let mut remapper = ButtonRemapper::new(Duration::from_millis(450));
        let t0 = Instant::now();
        assert_eq!(
            remapper.on_press(RemoteButton::App1, &profile, t0),
            vec![RemapEffect::PressKey(KeyCombo::new(vec![
                LogicalKey::LeftCtrl,
                LogicalKey::Space
            ]))]
        );
        assert_eq!(
            remapper.on_press(RemoteButton::Voice, &profile, t0),
            vec![
                RemapEffect::OpenMic,
                RemapEffect::PressKey(KeyCombo::single(LogicalKey::RightAlt))
            ]
        );

        let released = remapper.release_all();
        assert!(released.contains(&RemapEffect::ReleaseKey(KeyCombo::new(vec![
            LogicalKey::LeftCtrl,
            LogicalKey::Space
        ]))));
        assert!(released.contains(&RemapEffect::ReleaseKey(KeyCombo::single(
            LogicalKey::RightAlt
        ))));
        assert!(released.contains(&RemapEffect::CloseMic));
        assert!(remapper.release_all().is_empty());
    }

    #[test]
    fn tap_key_auto_repeats_when_no_long_press() {
        let mut profile = Profile {
            name: "Test".into(),
            bindings: Default::default(),
        };
        profile.set_binding(
            RemoteButton::Back,
            ButtonBinding::click_only(Action::TapKey {
                combo: KeyCombo::single(LogicalKey::Backspace),
            }),
        );

        let mut remapper = ButtonRemapper::new(Duration::from_millis(450));
        let t0 = Instant::now();

        // Immediate first fire on press
        assert_eq!(
            remapper.on_press(RemoteButton::Back, &profile, t0),
            vec![RemapEffect::TapKey(KeyCombo::single(LogicalKey::Backspace))]
        );
        // Before initial delay (380ms): no repeat
        assert!(remapper.tick(&profile, t0 + Duration::from_millis(200)).is_empty());
        // At 400ms: first repeat fires
        assert_eq!(
            remapper.tick(&profile, t0 + Duration::from_millis(400)),
            vec![(
                RemoteButton::Back,
                RemapEffect::TapKey(KeyCombo::single(LogicalKey::Backspace))
            )]
        );
        // After another 60ms: second repeat fires
        assert_eq!(
            remapper.tick(&profile, t0 + Duration::from_millis(460)),
            vec![(
                RemoteButton::Back,
                RemapEffect::TapKey(KeyCombo::single(LogicalKey::Backspace))
            )]
        );
        // Release stops repeats
        assert!(remapper.on_release(RemoteButton::Back, &profile, t0 + Duration::from_millis(480)).is_empty());
        assert!(remapper.tick(&profile, t0 + Duration::from_millis(600)).is_empty());
    }
}
