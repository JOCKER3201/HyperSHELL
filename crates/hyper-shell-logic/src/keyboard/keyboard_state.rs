// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/keyboardState.js
// See LICENSES/Apache-2.0.txt.
// The state machine is LatinIME's (AOSP android17-qpr2-release, KeyboardState.java, AlphabetShiftState.java,
// ShiftKeyState.java, ModifierKeyState.java).
//
// PORT: the state is a `State` struct changed in place (the JS functions return the state they were given; these
// return nothing); the shift, switch and modifier states are enums; `autoCaps === true` is a plain bool.

use crate::js::is_space;

// Which page the keyboard shows and its shift: LatinIME's KeyboardState.java with AlphabetShiftState.java,
// ShiftKeyState.java and ModifierKeyState.java. A state is a plain object; the functions change it and return it:
//   create(), onLoad(state, autoCaps), onPress(state, code, now, autoCaps),
//   onRelease(state, code, withSliding, now, autoCaps), onLongPress(state, code), onCodeInput(state, code, autoCaps),
//   onFinishSlidingInput(state, autoCaps), onUpdateShiftState(state, autoCaps),
//   elementOf(state, base)
// Codes are layouts.js codes. autoCaps says whether the text before the cursor wants a capital (autoCapsFor), as
// LatinIME's getCurrentAutoCapsState.

// ViewConfiguration.getDoubleTapTimeout(): a second press of shift within this time locks it
// (TimerHandler.startDoubleTapShiftKeyTimer).
pub const DOUBLE_TAP_SHIFT_MS: f64 = 300.0;
// config_longpress_shift_lock_timeout: holding shift this long locks it (the long press of baseForShiftKeyStyle).
pub const LONG_PRESS_SHIFT_LOCK_MS: f64 = 1200.0;

/// AlphabetShiftState's states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shift {
    Unshifted,
    Manual,
    ManualFromAutomatic,
    Automatic,
    Locked,
    LockShifted,
}

/// SWITCH_STATE_*.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchState {
    Alpha,
    SymbolBegin,
    Symbol,
    MomentaryAlphaSymbol,
    MomentarySymbolMore,
    MomentaryAlphaShift,
}

/// ShiftKeyState.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShiftKey {
    Releasing,
    Pressing,
    Chording,
    PressingOnShifted,
    Ignoring,
}

/// ModifierKeyState of the symbols key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolKey {
    Releasing,
    Pressing,
    Chording,
}

/// Which page the keyboard shows and its shift.
#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub alphabet: bool,
    pub shift: Shift,
    pub symbols_shifted: bool,
    pub switch_state: SwitchState,
    pub shift_key: ShiftKey,
    pub symbol_key: SymbolKey,
    pub double_tap_armed_until: f64,
    pub in_double_tap: bool,
    pub unshifted_from_shifted: bool,
    pub prev_main_was_locked: bool,
    pub prev_symbols_was_shifted: bool,
}

pub fn create() -> State {
    State {
        alphabet: true,
        shift: Shift::Unshifted,
        symbols_shifted: false,
        switch_state: SwitchState::Alpha,
        shift_key: ShiftKey::Releasing,
        symbol_key: SymbolKey::Releasing,
        double_tap_armed_until: 0.0,
        in_double_tap: false,
        unshifted_from_shifted: false,
        prev_main_was_locked: false,
        prev_symbols_was_shifted: false,
    }
}

pub fn is_shift_locked(state: &State) -> bool {
    matches!(state.shift, Shift::Locked | Shift::LockShifted)
}

pub fn is_manual_shifted(state: &State) -> bool {
    matches!(
        state.shift,
        Shift::Manual | Shift::ManualFromAutomatic | Shift::LockShifted
    )
}

pub fn is_shifted_or_locked(state: &State) -> bool {
    state.shift != Shift::Unshifted
}

// Whether the letters are capitals in the state's alphabet.
pub fn is_shifted(state: &State) -> bool {
    state.alphabet && state.shift != Shift::Unshifted
}

// AlphabetShiftState.setShifted.
fn set_shifted_state(state: &mut State, shifted: bool) {
    if shifted {
        match state.shift {
            Shift::Unshifted => state.shift = Shift::Manual,
            Shift::Automatic => state.shift = Shift::ManualFromAutomatic,
            Shift::Locked => state.shift = Shift::LockShifted,
            _ => {}
        }
    } else {
        match state.shift {
            Shift::Manual | Shift::ManualFromAutomatic | Shift::Automatic => {
                state.shift = Shift::Unshifted
            }
            Shift::LockShifted => state.shift = Shift::Locked,
            _ => {}
        }
    }
}

/// KeyboardState.setShifted(shiftMode).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShiftMode {
    Unshift,
    Manual,
    Automatic,
    LockShifted,
}

fn set_shifted(state: &mut State, mode: ShiftMode) {
    if !state.alphabet {
        return;
    }
    match mode {
        ShiftMode::Automatic => state.shift = Shift::Automatic,
        ShiftMode::Manual | ShiftMode::LockShifted => set_shifted_state(state, true),
        ShiftMode::Unshift => set_shifted_state(state, false),
    }
}

// KeyboardState.setShiftLocked.
fn set_shift_locked(state: &mut State, locked: bool) {
    if !state.alphabet {
        return;
    }
    if locked {
        if matches!(
            state.shift,
            Shift::Unshifted | Shift::Manual | Shift::ManualFromAutomatic | Shift::Automatic
        ) {
            state.shift = Shift::Locked;
        }
    } else {
        state.shift = Shift::Unshifted;
    }
}

fn set_alphabet(state: &mut State, auto_caps: bool) {
    state.alphabet = true;
    state.symbols_shifted = false;
    state.switch_state = SwitchState::Alpha;
    update_alphabet_shift_state(state, auto_caps);
}

// setSymbolsKeyboard / setSymbolsShiftedKeyboard: the alphabet's shift is reset.
fn set_symbols(state: &mut State, shifted: bool) {
    state.alphabet = false;
    state.symbols_shifted = shifted;
    state.shift = Shift::Unshifted;
    state.switch_state = SwitchState::SymbolBegin;
}

fn toggle_alphabet_and_symbols(state: &mut State, auto_caps: bool) {
    if state.alphabet {
        state.prev_main_was_locked = is_shift_locked(state);
        let shifted = state.prev_symbols_was_shifted;
        set_symbols(state, shifted);
        state.prev_symbols_was_shifted = false;
    } else {
        state.prev_symbols_was_shifted = state.symbols_shifted;
        set_alphabet(state, auto_caps);
        if state.prev_main_was_locked {
            set_shift_locked(state, true);
        }
        state.prev_main_was_locked = false;
    }
}

fn toggle_shift_in_symbols(state: &mut State) {
    let shifted = !state.symbols_shifted;
    set_symbols(state, shifted);
}

// KeyboardState.updateAlphabetShiftState: automatic shift when the text wants a capital, only while shift is up.
fn update_alphabet_shift_state(state: &mut State, auto_caps: bool) {
    if !state.alphabet {
        return;
    }
    if state.shift_key != ShiftKey::Releasing {
        return;
    }
    if !is_shift_locked(state) && state.shift_key != ShiftKey::Ignoring {
        if auto_caps {
            set_shifted(state, ShiftMode::Automatic);
        } else {
            set_shifted(
                state,
                if state.shift_key == ShiftKey::Chording {
                    ShiftMode::Manual
                } else {
                    ShiftMode::Unshift
                },
            );
        }
    }
}

// onLoadKeyboard: a new field starts on the alphabet, unlocked.
pub fn on_load(state: &mut State, auto_caps: bool) {
    set_shift_locked(state, false);
    state.shift = Shift::Unshifted;
    state.prev_main_was_locked = false;
    state.prev_symbols_was_shifted = false;
    state.shift_key = ShiftKey::Releasing;
    state.symbol_key = SymbolKey::Releasing;
    state.double_tap_armed_until = 0.0;
    state.in_double_tap = false;
    set_alphabet(state, auto_caps);
}

pub fn on_update_shift_state(state: &mut State, auto_caps: bool) {
    update_alphabet_shift_state(state, auto_caps);
}

fn on_press_shift(state: &mut State, now: f64) {
    if state.alphabet {
        state.in_double_tap = now < state.double_tap_armed_until;
        if !state.in_double_tap {
            state.double_tap_armed_until = now + DOUBLE_TAP_SHIFT_MS;
        }
        if state.in_double_tap {
            // Double tapped while manual or automatic shifted: lock. While unshifted it is the second tap that
            // unlocked, ignored.
            if is_manual_shifted(state) || state.unshifted_from_shifted {
                set_shift_locked(state, true);
            }
        } else if is_shift_locked(state) {
            set_shifted(state, ShiftMode::LockShifted);
            state.shift_key = ShiftKey::Pressing;
        } else if state.shift == Shift::Automatic {
            set_shifted(state, ShiftMode::Manual);
            state.shift_key = ShiftKey::Pressing;
        } else if is_shifted_or_locked(state) {
            state.shift_key = ShiftKey::PressingOnShifted;
        } else {
            set_shifted(state, ShiftMode::Manual);
            state.shift_key = ShiftKey::Pressing;
        }
    } else {
        toggle_shift_in_symbols(state);
        state.switch_state = SwitchState::MomentarySymbolMore;
        state.shift_key = ShiftKey::Pressing;
    }
}

fn on_release_shift(state: &mut State, with_sliding: bool, auto_caps: bool) {
    if state.alphabet {
        let locked = is_shift_locked(state);
        state.unshifted_from_shifted = false;
        if state.in_double_tap {
            state.in_double_tap = false;
        } else if state.shift_key == ShiftKey::Chording {
            if state.shift == Shift::LockShifted {
                set_shift_locked(state, true);
            } else {
                set_shifted(state, ShiftMode::Unshift);
            }
            state.shift_key = ShiftKey::Releasing;
            update_alphabet_shift_state(state, auto_caps);
            return;
        } else if state.shift == Shift::LockShifted && with_sliding {
            set_shift_locked(state, true);
        } else if is_manual_shifted(state) && with_sliding {
            state.switch_state = SwitchState::MomentaryAlphaShift;
        } else if locked
            && state.shift != Shift::LockShifted
            && matches!(
                state.shift_key,
                ShiftKey::Pressing | ShiftKey::PressingOnShifted
            )
            && !with_sliding
        {
            // Shift was long pressed: this release is ignored.
        } else if locked && state.shift_key != ShiftKey::Ignoring && !with_sliding {
            set_shift_locked(state, false);
        } else if !with_sliding
            && ((is_shifted_or_locked(state) && state.shift_key == ShiftKey::PressingOnShifted)
                || (state.shift == Shift::ManualFromAutomatic
                    && state.shift_key == ShiftKey::Pressing))
        {
            // Shift pressed on a shifted page, or a manual shift made from an automatic one: this release unshifts.
            set_shifted(state, ShiftMode::Unshift);
            state.unshifted_from_shifted = true;
        }
    } else if state.shift_key == ShiftKey::Chording {
        toggle_shift_in_symbols(state);
    }
    state.shift_key = ShiftKey::Releasing;
}

fn other_key_pressed(state: &mut State) {
    match state.shift_key {
        ShiftKey::Pressing => state.shift_key = ShiftKey::Chording,
        ShiftKey::PressingOnShifted => state.shift_key = ShiftKey::Ignoring,
        _ => {}
    }
    if state.symbol_key == SymbolKey::Pressing {
        state.symbol_key = SymbolKey::Chording;
    }
}

// KeyboardState.onPressKey.
pub fn on_press(state: &mut State, code: &str, now: f64, auto_caps: bool) {
    if code != "shift" {
        state.double_tap_armed_until = 0.0;
    }
    match code {
        "shift" => on_press_shift(state, now),
        // Handled on release.
        "capslock" => {}
        "symbols" => {
            toggle_alphabet_and_symbols(state, auto_caps);
            state.symbol_key = SymbolKey::Pressing;
            state.switch_state = SwitchState::MomentaryAlphaSymbol;
        }
        // The symbols pages' shift key (!code/key_shift).
        "moreSymbols" => on_press_shift(state, now),
        _ => other_key_pressed(state),
    }
}

// KeyboardState.onReleaseKey.
pub fn on_release(state: &mut State, code: &str, with_sliding: bool, _now: f64, auto_caps: bool) {
    match code {
        "shift" | "moreSymbols" => on_release_shift(state, with_sliding, auto_caps),
        "capslock" => {
            let locked = is_shift_locked(state);
            set_shift_locked(state, !locked);
        }
        "symbols" => {
            if state.symbol_key == SymbolKey::Chording {
                toggle_alphabet_and_symbols(state, auto_caps);
            } else if !with_sliding {
                state.prev_symbols_was_shifted = false;
            }
            state.symbol_key = SymbolKey::Releasing;
        }
        _ => {}
    }
}

// A finger that slid from a modifier key lifted: back to the page it left (onFinishSlidingInput).
pub fn on_finish_sliding_input(state: &mut State, auto_caps: bool) {
    match state.switch_state {
        SwitchState::MomentaryAlphaSymbol => toggle_alphabet_and_symbols(state, auto_caps),
        SwitchState::MomentarySymbolMore => toggle_shift_in_symbols(state),
        SwitchState::MomentaryAlphaShift => set_alphabet(state, auto_caps),
        _ => {}
    }
}

// The shift key held long: caps lock (the shift key's !code/key_capslock, then its release is ignored).
pub fn on_long_press(state: &mut State, code: &str) {
    if code == "shift" && state.alphabet {
        let locked = is_shift_locked(state);
        set_shift_locked(state, !locked);
        state.in_double_tap = false;
    }
}

// KeyboardState.onEvent after a key typed something: the SWITCH_STATE machine (a symbol, then a space or an enter,
// goes back to the alphabet), and the shift updated for the next letter.
pub fn on_code_input(state: &mut State, code: &str, auto_caps: bool) {
    let space_or_enter = matches!(code, "space" | "enter" | " " | "\n");
    let text_code = code == "space"
        || code == "enter"
        || (!code.is_empty()
            && ![
                "shift",
                "capslock",
                "delete",
                "symbols",
                "moreSymbols",
                "hide",
            ]
            .contains(&code));
    match state.switch_state {
        SwitchState::MomentaryAlphaSymbol => {
            if code == "symbols" {
                state.switch_state = if state.alphabet {
                    SwitchState::Alpha
                } else {
                    SwitchState::SymbolBegin
                };
            }
        }
        SwitchState::MomentarySymbolMore => {
            if code == "shift" || code == "moreSymbols" {
                state.switch_state = SwitchState::SymbolBegin;
            }
        }
        SwitchState::SymbolBegin => {
            if !space_or_enter && text_code {
                state.switch_state = SwitchState::Symbol;
            }
        }
        SwitchState::Symbol if space_or_enter => {
            toggle_alphabet_and_symbols(state, auto_caps);
            state.prev_symbols_was_shifted = false;
        }
        _ => {}
    }
    if text_code {
        update_alphabet_shift_state(state, auto_caps);
    }
}

// The element name for a state on a base element: "alphabet" (its shifted forms, "symbols", "symbolsShifted"), "phone"
// ("phone" and "phoneSymbols", KeyboardSwitcher.setSymbolsKeyboard in phone mode) or "number" (one page).
pub fn element_of(state: &State, base: &str) -> &'static str {
    if base == "number" {
        return "number";
    }
    if base == "phone" {
        return if state.alphabet {
            "phone"
        } else {
            "phoneSymbols"
        };
    }
    if !state.alphabet {
        return if state.symbols_shifted {
            "symbolsShifted"
        } else {
            "symbols"
        };
    }
    match state.shift {
        Shift::Manual | Shift::ManualFromAutomatic => "alphabetManualShifted",
        Shift::Automatic => "alphabetAutomaticShifted",
        Shift::Locked => "alphabetShiftLocked",
        Shift::LockShifted => "alphabetShiftLockShifted",
        Shift::Unshifted => "alphabet",
    }
}

// Whether the text before the cursor wants a capital (TextUtils.getCapsMode with CAP_MODE_SENTENCES, minimal): at the
// start, after a newline, or after a sentence's end and a space.
pub fn auto_caps_for(text_before_cursor: &str, auto_caps: bool) -> bool {
    if !auto_caps {
        return false;
    }
    let text = text_before_cursor;
    // /^\s*$/
    if text.chars().all(is_space) {
        return true;
    }
    // /\n\s*$/: the trailing white space holds a newline.
    let without_trailing = text.trim_end_matches(is_space);
    let trailing = &text[without_trailing.len()..];
    if trailing.contains('\n') {
        return true;
    }
    // /[.?!…]["'”’»)\]]*\s+$/
    if trailing.is_empty() {
        return false;
    }
    let without_closers = without_trailing.trim_end_matches(['"', '\'', '”', '’', '»', ')', ']']);
    without_closers.ends_with(['.', '?', '!', '…'])
}

#[cfg(test)]
mod tests {
    use super as state_machine;
    use super::State;

    // A tap as PointerTracker plays it: the press, the code input on the release, the release.
    fn tap(state: &mut State, code: &str, t: f64) {
        tap_caps(state, code, t, false);
    }

    fn tap_caps(state: &mut State, code: &str, t: f64, auto_caps: bool) {
        state_machine::on_press(state, code, t, auto_caps);
        state_machine::on_code_input(state, code, auto_caps);
        state_machine::on_release(state, code, false, t + 50.0, auto_caps);
    }

    fn fresh() -> State {
        let mut state = state_machine::create();
        state_machine::on_load(&mut state, false);
        state
    }

    fn element(state: &State) -> &'static str {
        state_machine::element_of(state, "alphabet")
    }

    #[test]
    fn tap_shift_then_letter() {
        let mut state = fresh();
        tap(&mut state, "shift", 1000.0);
        assert_eq!(element(&state), "alphabetManualShifted");
        tap(&mut state, "a", 2000.0);
        assert_eq!(element(&state), "alphabet");
    }

    #[test]
    fn double_tap_locks_and_tap_unlocks() {
        let mut state = fresh();
        tap(&mut state, "shift", 1000.0);
        tap(&mut state, "shift", 1200.0);
        assert_eq!(element(&state), "alphabetShiftLocked");
        tap(&mut state, "a", 2000.0);
        tap(&mut state, "b", 2200.0);
        assert_eq!(element(&state), "alphabetShiftLocked");
        tap(&mut state, "shift", 3000.0);
        assert_eq!(element(&state), "alphabet");
    }

    #[test]
    fn slow_second_tap_unshifts() {
        let mut state = fresh();
        tap(&mut state, "shift", 1000.0);
        tap(
            &mut state,
            "shift",
            1000.0 + state_machine::DOUBLE_TAP_SHIFT_MS + 100.0,
        );
        assert_eq!(element(&state), "alphabet");
    }

    #[test]
    fn long_press_locks() {
        let mut state = fresh();
        state_machine::on_press(&mut state, "shift", 1000.0, false);
        state_machine::on_long_press(&mut state, "shift");
        assert_eq!(element(&state), "alphabetShiftLocked");
        state_machine::on_release(&mut state, "shift", false, 2300.0, false);
        assert_eq!(element(&state), "alphabetShiftLocked");
    }

    #[test]
    fn symbols_pages() {
        let mut state = fresh();
        tap(&mut state, "symbols", 1000.0);
        assert_eq!(element(&state), "symbols");
        tap(&mut state, "moreSymbols", 1500.0);
        assert_eq!(element(&state), "symbolsShifted");
        tap(&mut state, "moreSymbols", 2000.0);
        assert_eq!(element(&state), "symbols");
        tap(&mut state, "symbols", 2500.0);
        assert_eq!(element(&state), "alphabet");
    }

    #[test]
    fn symbol_then_space_goes_back() {
        let mut state = fresh();
        tap(&mut state, "symbols", 1000.0);
        tap(&mut state, "1", 1500.0);
        assert_eq!(element(&state), "symbols");
        tap(&mut state, "space", 2000.0);
        assert_eq!(element(&state), "alphabet");
        // A space right after switching stays on the symbols.
        tap(&mut state, "symbols", 3000.0);
        tap(&mut state, "space", 3500.0);
        assert_eq!(element(&state), "symbols");
    }

    #[test]
    fn momentary_symbols() {
        // ?123 pressed, the finger slid to a symbol and lifted there: the symbol typed, back to the alphabet.
        let mut state = fresh();
        state_machine::on_press(&mut state, "symbols", 1000.0, false);
        assert_eq!(element(&state), "symbols");
        state_machine::on_release(&mut state, "symbols", true, 1100.0, false);
        state_machine::on_press(&mut state, "1", 1100.0, false);
        state_machine::on_code_input(&mut state, "1", false);
        state_machine::on_release(&mut state, "1", false, 1200.0, false);
        state_machine::on_finish_sliding_input(&mut state, false);
        assert_eq!(element(&state), "alphabet");
        // Chording: a key pressed while ?123 is held, then ?123 released.
        let mut chord = fresh();
        state_machine::on_press(&mut chord, "symbols", 1000.0, false);
        state_machine::on_press(&mut chord, "1", 1100.0, false);
        state_machine::on_code_input(&mut chord, "1", false);
        state_machine::on_release(&mut chord, "1", false, 1150.0, false);
        state_machine::on_release(&mut chord, "symbols", false, 1200.0, false);
        assert_eq!(element(&chord), "alphabet");
    }

    #[test]
    fn chording_shift() {
        let mut state = fresh();
        state_machine::on_press(&mut state, "shift", 1000.0, false);
        state_machine::on_press(&mut state, "a", 1100.0, false);
        state_machine::on_code_input(&mut state, "A", false);
        state_machine::on_release(&mut state, "a", false, 1150.0, false);
        assert_eq!(element(&state), "alphabetManualShifted");
        state_machine::on_release(&mut state, "shift", false, 1200.0, false);
        assert_eq!(element(&state), "alphabet");
    }

    #[test]
    fn locked_survives_symbols() {
        let mut state = fresh();
        tap(&mut state, "shift", 1000.0);
        tap(&mut state, "shift", 1100.0);
        tap(&mut state, "symbols", 2000.0);
        tap(&mut state, "symbols", 3000.0);
        assert_eq!(element(&state), "alphabetShiftLocked");
    }

    #[test]
    fn automatic_shift() {
        let mut state = state_machine::create();
        state_machine::on_load(&mut state, true);
        assert_eq!(element(&state), "alphabetAutomaticShifted");
        tap_caps(&mut state, "H", 1000.0, false);
        assert_eq!(element(&state), "alphabet");
        state_machine::on_update_shift_state(&mut state, true);
        assert_eq!(element(&state), "alphabetAutomaticShifted");
        // Shift tapped while automatic: manual, then back to none on the release (manual from automatic).
        tap_caps(&mut state, "shift", 2000.0, true);
        assert_eq!(element(&state), "alphabet");
    }

    #[test]
    fn phone_and_number_elements() {
        let mut state = fresh();
        assert_eq!(state_machine::element_of(&state, "phone"), "phone");
        tap(&mut state, "symbols", 1000.0);
        assert_eq!(state_machine::element_of(&state, "phone"), "phoneSymbols");
        assert_eq!(state_machine::element_of(&state, "number"), "number");
    }

    #[test]
    fn auto_caps_for() {
        assert!(state_machine::auto_caps_for("", true));
        assert!(!state_machine::auto_caps_for("", false));
        assert!(state_machine::auto_caps_for("Hello. ", true));
        assert!(state_machine::auto_caps_for("Really? ", true));
        assert!(state_machine::auto_caps_for("line\n", true));
        assert!(!state_machine::auto_caps_for("Hello", true));
        assert!(!state_machine::auto_caps_for("Hello ", true));
        assert!(!state_machine::auto_caps_for("e.g.", true));
    }
}
