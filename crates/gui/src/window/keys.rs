//! Which keys the window keeps for itself wherever the person is typing, and what each asks for.
//!
//! A key reaches the window by one of three paths: from iced when no widget kept it, from the
//! plain prompt while it has the keyboard, and on its way to nvim in Vim Input. Each path has a
//! function here, and all three keep the same keys. A key that only one widget acts on belongs
//! with that widget.
//!
//! The first path has a second function for while a Sessions List has focus, when no prompt has
//! the keyboard. It keeps the same keys, and turns the keys that move the list's cursor into
//! [`ListKey`]s.

use iced::keyboard::key::{Named, Physical};
use iced::keyboard::{self, Key, Modifiers};
use iced::widget::text_editor::{Binding, KeyPress, Status};

use super::Message;
use crate::layout::{Axis, Direction, Kind};

/// What a Layout key asks for, which acts on the focused Panel (ADR-0020). Each is pressed with
/// Option on macOS and Alt elsewhere, with the letters of i3's default keys. [`Self::Close`] is
/// Command-W as in other desktop apps, and also Option-Shift-Q on macOS and Alt-Shift-Q
/// elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutKey {
    /// Focus for the Content Panel next to the focused Panel this way: H, J, K or L.
    Focus(Direction),
    /// A move of the focused Panel one place this way: H, J, K or L with Shift.
    Move(Direction),
    /// Room for the next Panel beside the focused one along this axis: C for horizontal and V
    /// for vertical.
    Split(Axis),
    /// The Panel around the focused Panel shown as this kind: T for a Tab Panel.
    Arrange(Kind),
    /// The Split Panel around the focused Panel turned to its other axis: E.
    ToggleSplit,
    /// Focus for the Panel around the focused Panel: A.
    FocusParent,
    /// The focused Panel expanded to fill the window and put back again: F.
    ToggleFullscreen,
    /// The focused Panel closed with everything inside it, which leaves every Session open:
    /// Command-W on macOS and Control-W elsewhere, or Option-Shift-Q on macOS and Alt-Shift-Q
    /// elsewhere.
    Close,
}

/// What a key pressed in a focused Sessions List asks of it, each with no modifier held. They
/// follow vim, as the Layout keys do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKey {
    /// The cursor one row up: K or the Up arrow.
    Up,
    /// The cursor one row down: J or the Down arrow.
    Down,
    /// The Session under the cursor chosen, as a click on its row chooses it: Return.
    Choose,
}

/// A key the person pressed, as it is before the modifiers held change what it types.
struct Pressed<'a> {
    /// The key, without the modifiers applied. On macOS, Option changes the character a key
    /// types, and this is the character it types without Option.
    key: &'a Key,
    /// Where the key is on the keyboard, which gives its Latin letter in a layout that has none.
    physical: Physical,
    /// The modifiers held.
    modifiers: Modifiers,
}

impl<'a> Pressed<'a> {
    /// Returns the key pressed in `event`, or nothing if `event` is not a key press.
    fn of(event: &'a keyboard::Event) -> Option<Self> {
        let keyboard::Event::KeyPressed {
            key,
            physical_key,
            modifiers,
            ..
        } = event
        else {
            return None;
        };
        Some(Self {
            key,
            physical: *physical_key,
            modifiers: *modifiers,
        })
    }

    /// Returns the Latin letter or digit of the key in lower case, whether or not Shift is held.
    fn letter(&self) -> Option<char> {
        let letter = self.key.to_latin(self.physical)?;
        Some(letter.to_ascii_lowercase())
    }

    /// Returns the message the key sends wherever the person is typing, if the window keeps it:
    /// one of the shortcuts of [`command_shortcut`], Option-Return, or a Layout key.
    fn kept(&self) -> Option<Message> {
        if self.is_option_return() {
            return Some(Message::NewSession);
        }
        let shortcut = command_shortcut(self.key, self.modifiers);
        shortcut.or_else(|| self.layout_key().map(Message::Layout))
    }

    /// Returns whether the key is Option-Return, Alt-Enter off macOS, which opens an Empty
    /// Session View as Command-N does. It is the key i3 opens a terminal with. Because the
    /// window keeps it, it no longer starts a new line in the plain prompt, and no longer leaves
    /// insert mode in nvim to send the prompt.
    fn is_option_return(&self) -> bool {
        self.modifiers == Modifiers::ALT && *self.key == Key::Named(Named::Enter)
    }

    /// Returns what the key asks of the Layout, if it is a Layout key: a letter pressed with
    /// Alt, with or without Shift, and with no other modifier.
    fn layout_key(&self) -> Option<LayoutKey> {
        if self.modifiers.difference(Modifiers::SHIFT) != Modifiers::ALT {
            return None;
        }
        let letter = self.letter()?;
        if self.modifiers.shift() {
            shifted(letter)
        } else {
            unshifted(letter)
        }
    }

    /// Returns what the key asks of a focused Sessions List, if it is one of [`ListKey`]'s keys
    /// pressed with no modifier.
    fn list_key(&self) -> Option<ListKey> {
        if !self.modifiers.is_empty() {
            return None;
        }
        match (self.key, self.letter()) {
            (Key::Named(Named::ArrowUp), _) | (_, Some('k')) => Some(ListKey::Up),
            (Key::Named(Named::ArrowDown), _) | (_, Some('j')) => Some(ListKey::Down),
            (Key::Named(Named::Enter), _) => Some(ListKey::Choose),
            _ => None,
        }
    }

    /// Returns whether the key is Control-C, which interrupts in Vim Input.
    fn is_control_c(&self) -> bool {
        self.modifiers == Modifiers::CTRL && self.letter() == Some('c')
    }
}

/// Returns the direction that `letter` stands for in vim and in i3.
fn direction(letter: char) -> Option<Direction> {
    match letter {
        'h' => Some(Direction::Left),
        'j' => Some(Direction::Down),
        'k' => Some(Direction::Up),
        'l' => Some(Direction::Right),
        _ => None,
    }
}

/// Returns what the Layout key `letter` asks for when pressed without Shift.
fn unshifted(letter: char) -> Option<LayoutKey> {
    match letter {
        'c' => Some(LayoutKey::Split(Axis::Horizontal)),
        'v' => Some(LayoutKey::Split(Axis::Vertical)),
        't' => Some(LayoutKey::Arrange(Kind::Tabs)),
        'e' => Some(LayoutKey::ToggleSplit),
        'a' => Some(LayoutKey::FocusParent),
        'f' => Some(LayoutKey::ToggleFullscreen),
        letter => direction(letter).map(LayoutKey::Focus),
    }
}

/// Returns what the Layout key `letter` asks for when pressed with Shift. Q closes the focused
/// Panel, the same as Command-W.
fn shifted(letter: char) -> Option<LayoutKey> {
    match letter {
        'q' => Some(LayoutKey::Close),
        letter => direction(letter).map(LayoutKey::Move),
    }
}

/// Returns the message a key sends that no widget kept, if any: Escape interrupts, and the keys
/// the window keeps everywhere work here too.
pub fn shortcut(event: &keyboard::Event) -> Option<Message> {
    let pressed = Pressed::of(event)?;
    match pressed.key {
        Key::Named(Named::Escape) => Some(Message::Interrupt),
        _ => pressed.kept(),
    }
}

/// Returns the message a key sends that no widget kept while a Sessions List has focus, if any:
/// what it asks of the list's cursor, or else what [`shortcut`] says it sends.
pub fn in_list(event: &keyboard::Event) -> Option<Message> {
    let listed = Pressed::of(event).and_then(|pressed| pressed.list_key());
    listed.map(Message::ListKey).or_else(|| shortcut(event))
}

/// Returns the message that `key`, pressed with `modifiers`, sends wherever the person is
/// typing, if it is one of the window's shortcuts. Each is pressed with Command on macOS and
/// Control elsewhere: Enter sends the prompt in any mode of nvim, N starts a new Session,
/// Shift+N starts a Scratch Session, G shows the Session that has waited longest, and W closes
/// the focused Panel. They need not match the TUI's keys (ADR-0010).
fn command_shortcut(key: &Key, modifiers: Modifiers) -> Option<Message> {
    use keyboard::Key::Character;
    if !modifiers.command() {
        return None;
    }
    match key.as_ref() {
        Key::Named(Named::Enter) => Some(Message::Submit),
        Character("n") if modifiers.shift() => Some(Message::NewScratchSession),
        Character("n") => Some(Message::NewSession),
        Character("g") => Some(Message::LongestWaiting),
        Character("w") => Some(Message::Layout(LayoutKey::Close)),
        _ => None,
    }
}

/// Returns what a key pressed in the plain prompt does: what the window keeps it for, or else
/// what the prompt does with it by default. A key the window keeps types nothing. A prompt
/// without the keyboard leaves every key alone, so that the key reaches the window once, by
/// [`shortcut`], however many prompts are drawn.
pub fn prompt_binding(press: KeyPress) -> Option<Binding<Message>> {
    if !matches!(press.status, Status::Focused { .. }) {
        return None;
    }
    let pressed = Pressed {
        key: &press.key,
        physical: press.physical_key,
        modifiers: press.modifiers,
    };
    match pressed.kept() {
        Some(message) => Some(Binding::Custom(message)),
        None => Binding::from_key_press(press),
    }
}

/// Returns the message for a key pressed while the person types into nvim. Releasing a key means
/// nothing to nvim.
pub fn pressed(event: keyboard::Event) -> Option<Message> {
    matches!(event, keyboard::Event::KeyPressed { .. }).then_some(Message::Key(event))
}

/// Returns the message a key pressed in Vim Input sends instead of going to nvim, if the window
/// keeps it. Control-C interrupts, because Escape belongs to nvim, and the keys the window keeps
/// everywhere work here too.
pub fn kept_from_nvim(event: &keyboard::Event) -> Option<Message> {
    let pressed = Pressed::of(event)?;
    if pressed.is_control_c() {
        return Some(Message::Interrupt);
    }
    pressed.kept()
}

#[cfg(test)]
mod tests {
    use iced::keyboard::key::{Code, NativeCode};

    use super::*;

    /// Every Layout key: its letter, whether Shift is held, and what it asks for.
    const LAYOUT_KEYS: [(&str, bool, LayoutKey); 15] = [
        ("h", false, LayoutKey::Focus(Direction::Left)),
        ("j", false, LayoutKey::Focus(Direction::Down)),
        ("k", false, LayoutKey::Focus(Direction::Up)),
        ("l", false, LayoutKey::Focus(Direction::Right)),
        ("h", true, LayoutKey::Move(Direction::Left)),
        ("j", true, LayoutKey::Move(Direction::Down)),
        ("k", true, LayoutKey::Move(Direction::Up)),
        ("l", true, LayoutKey::Move(Direction::Right)),
        ("c", false, LayoutKey::Split(Axis::Horizontal)),
        ("v", false, LayoutKey::Split(Axis::Vertical)),
        ("t", false, LayoutKey::Arrange(Kind::Tabs)),
        ("e", false, LayoutKey::ToggleSplit),
        ("a", false, LayoutKey::FocusParent),
        ("f", false, LayoutKey::ToggleFullscreen),
        ("q", true, LayoutKey::Close),
    ];

    /// A place on the keyboard that says nothing about the key there.
    const UNKNOWN: Physical = Physical::Unidentified(NativeCode::Unidentified);

    /// Returns a press of the key that types `character` at `physical`, with `modifiers` held.
    /// With Alt held, the character typed is another, as Option makes it on macOS.
    fn press_at(character: &str, physical: Physical, modifiers: Modifiers) -> keyboard::Event {
        let typed = if modifiers.alt() {
            "\u{2d9}"
        } else {
            character
        };
        keyboard::Event::KeyPressed {
            key: Key::Character(character.into()),
            modified_key: Key::Character(typed.into()),
            physical_key: physical,
            location: keyboard::Location::Standard,
            modifiers,
            text: Some(typed.into()),
            repeat: false,
        }
    }

    /// Returns a press of the key that types `character`, with `modifiers` held.
    fn press(character: &str, modifiers: Modifiers) -> keyboard::Event {
        press_at(character, UNKNOWN, modifiers)
    }

    /// Returns the modifiers held for a Layout key, with or without Shift.
    fn alt(shift: bool) -> Modifiers {
        if shift {
            Modifiers::ALT | Modifiers::SHIFT
        } else {
            Modifiers::ALT
        }
    }

    /// Returns what `message` asks of the Layout, if it is a Layout key's.
    fn asked(message: Option<&Message>) -> Option<LayoutKey> {
        match message {
            Some(Message::Layout(key)) => Some(*key),
            _ => None,
        }
    }

    /// Returns what the plain prompt does with `event`, a key press, while it has the keyboard
    /// or not.
    fn bound(event: keyboard::Event, focused: bool) -> Option<Binding<Message>> {
        let keyboard::Event::KeyPressed {
            key,
            modified_key,
            physical_key,
            modifiers,
            text,
            ..
        } = event
        else {
            return None;
        };
        let status = if focused {
            Status::Focused { is_hovered: false }
        } else {
            Status::Active
        };
        prompt_binding(KeyPress {
            key,
            modified_key,
            physical_key,
            modifiers,
            text,
            status,
        })
    }

    #[test]
    fn every_layout_key_reaches_the_window_when_no_widget_kept_it() {
        for (letter, shift, key) in LAYOUT_KEYS {
            let pressed = press(letter, alt(shift));
            assert_eq!(asked(shortcut(&pressed).as_ref()), Some(key), "{letter}");
        }
    }

    #[test]
    fn every_layout_key_reaches_the_window_from_the_plain_prompt_and_types_nothing() {
        for (letter, shift, key) in LAYOUT_KEYS {
            let binding = bound(press(letter, alt(shift)), true);
            let Some(Binding::Custom(message)) = binding else {
                panic!("{letter} should be kept from the prompt");
            };
            assert_eq!(asked(Some(&message)), Some(key), "{letter}");
        }
    }

    #[test]
    fn every_layout_key_is_kept_from_nvim() {
        for (letter, shift, key) in LAYOUT_KEYS {
            let pressed = press(letter, alt(shift));
            let kept = kept_from_nvim(&pressed);
            assert_eq!(asked(kept.as_ref()), Some(key), "{letter}");
        }
    }

    #[test]
    fn a_layout_key_is_told_by_its_letter_however_it_arrives() {
        let left = Some(LayoutKey::Move(Direction::Left));
        let upper = press("H", alt(true));
        assert_eq!(asked(shortcut(&upper).as_ref()), left);
        let cyrillic = press_at("\u{440}", Physical::Code(Code::KeyH), alt(true));
        assert_eq!(asked(shortcut(&cyrillic).as_ref()), left);
    }

    #[test]
    fn a_letter_is_a_layout_key_only_with_alt_and_no_other_modifier() {
        let held = [
            Modifiers::empty(),
            Modifiers::SHIFT,
            Modifiers::ALT | Modifiers::CTRL,
            Modifiers::ALT | Modifiers::LOGO,
        ];
        for modifiers in held {
            assert!(asked(shortcut(&press("h", modifiers)).as_ref()).is_none());
        }
        let unkept = [("q", false), ("c", true), ("x", false), ("x", true)];
        for (letter, shift) in unkept {
            let pressed = press(letter, alt(shift));
            assert!(shortcut(&pressed).is_none(), "{letter} with Shift {shift}");
        }
        let released = keyboard::Event::ModifiersChanged(Modifiers::ALT);
        assert!(shortcut(&released).is_none() && kept_from_nvim(&released).is_none());
    }

    #[test]
    fn a_prompt_without_the_keyboard_leaves_every_key_to_the_window() {
        assert!(bound(press("h", Modifiers::ALT), false).is_none());
        assert!(bound(press("n", Modifiers::COMMAND), false).is_none());
        let typed = bound(press("h", Modifiers::empty()), true);
        assert!(matches!(typed, Some(Binding::Insert('h'))));
        assert!(bound(keyboard::Event::ModifiersChanged(Modifiers::ALT), true).is_none());
    }

    #[test]
    fn control_c_interrupts_in_vim_input_and_alt_c_does_not() {
        let interrupt = kept_from_nvim(&press("c", Modifiers::CTRL));
        assert!(matches!(interrupt, Some(Message::Interrupt)));
        let split = Some(LayoutKey::Split(Axis::Horizontal));
        let alt_c = kept_from_nvim(&press("c", Modifiers::ALT));
        assert_eq!(asked(alt_c.as_ref()), split);
        assert!(kept_from_nvim(&press("c", Modifiers::empty())).is_none());
        let escape = keyboard::Event::KeyPressed {
            key: Key::Named(Named::Escape),
            modified_key: Key::Named(Named::Escape),
            physical_key: UNKNOWN,
            location: keyboard::Location::Standard,
            modifiers: Modifiers::empty(),
            text: None,
            repeat: false,
        };
        assert!(kept_from_nvim(&escape).is_none());
        assert!(matches!(shortcut(&escape), Some(Message::Interrupt)));
    }

    /// Returns a press of the named key `named`, with `modifiers` held.
    fn named(named: Named, modifiers: Modifiers) -> keyboard::Event {
        keyboard::Event::KeyPressed {
            key: Key::Named(named),
            modified_key: Key::Named(named),
            physical_key: UNKNOWN,
            location: keyboard::Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        }
    }

    /// Returns what a focused Sessions List hears of `event`, if it is one of its own keys.
    fn listed(event: &keyboard::Event) -> Option<ListKey> {
        match in_list(event) {
            Some(Message::ListKey(key)) => Some(key),
            _ => None,
        }
    }

    #[test]
    fn a_focused_sessions_list_hears_j_k_the_arrows_and_return_with_no_modifier() {
        let none = Modifiers::empty();
        let heard = [
            (press("j", none), ListKey::Down),
            (press("k", none), ListKey::Up),
            (named(Named::ArrowDown, none), ListKey::Down),
            (named(Named::ArrowUp, none), ListKey::Up),
            (named(Named::Enter, none), ListKey::Choose),
            (
                press_at("\u{43e}", Physical::Code(Code::KeyJ), none),
                ListKey::Down,
            ),
        ];
        for (event, key) in heard {
            assert_eq!(listed(&event), Some(key), "{event:?}");
        }
        let unheard = [
            press("j", Modifiers::SHIFT),
            press("k", Modifiers::CTRL),
            named(Named::ArrowDown, Modifiers::SHIFT),
            press("x", none),
        ];
        for event in unheard {
            assert_eq!(listed(&event), None, "{event:?}");
        }
        assert!(in_list(&press("x", none)).is_none());
        assert!(in_list(&keyboard::Event::ModifiersChanged(none)).is_none());
    }

    #[test]
    fn a_focused_sessions_list_leaves_the_windows_keys_to_the_window() {
        let right = in_list(&press("l", Modifiers::ALT));
        assert_eq!(
            asked(right.as_ref()),
            Some(LayoutKey::Focus(Direction::Right))
        );
        let new = in_list(&press("n", Modifiers::COMMAND));
        assert!(matches!(new, Some(Message::NewSession)), "{new:?}");
        let escape = in_list(&named(Named::Escape, Modifiers::empty()));
        assert!(matches!(escape, Some(Message::Interrupt)), "{escape:?}");
    }

    #[test]
    fn shortcuts_are_pressed_with_the_command_key() {
        let command = Modifiers::COMMAND;
        let shortcuts = [
            (Key::Named(Named::Enter), "Submit"),
            (Key::Character("n".into()), "NewSession"),
            (Key::Character("g".into()), "LongestWaiting"),
            (Key::Character("w".into()), "Layout(Close)"),
        ];
        for (key, message) in shortcuts {
            let found = command_shortcut(&key, command).map(|m| format!("{m:?}"));
            assert_eq!(found.as_deref(), Some(message));
            assert!(command_shortcut(&key, Modifiers::empty()).is_none());
        }
        for gone in ["q", "]", "["] {
            assert!(command_shortcut(&Key::Character(gone.into()), command).is_none());
        }
        assert!(command_shortcut(&Key::Named(Named::Tab), command).is_none());
    }

    /// Returns what `event` sends by each path a key takes to the window, as `Debug` text: when
    /// no widget kept it, in a focused Sessions List, from the plain prompt, and in Vim Input.
    fn sent_by_every_path(event: &keyboard::Event) -> Vec<Option<String>> {
        let text = |message: Option<Message>| message.map(|message| format!("{message:?}"));
        let prompt = match bound(event.clone(), true) {
            Some(Binding::Custom(message)) => Some(message),
            _ => None,
        };
        vec![
            text(shortcut(event)),
            text(in_list(event)),
            text(prompt),
            text(kept_from_nvim(event)),
        ]
    }

    #[test]
    fn command_w_closes_the_focused_panel_by_every_path() {
        let close = Some("Layout(Close)".to_owned());
        let sent = sent_by_every_path(&press("w", Modifiers::COMMAND));
        assert_eq!(sent, vec![close; 4]);
    }

    #[test]
    fn option_return_opens_an_empty_session_view_by_every_path_and_command_return_sends() {
        let new = Some("NewSession".to_owned());
        let sent = sent_by_every_path(&named(Named::Enter, Modifiers::ALT));
        assert_eq!(sent, vec![new; 4]);
        let submit = Some("Submit".to_owned());
        let sent = sent_by_every_path(&named(Named::Enter, Modifiers::COMMAND));
        assert_eq!(sent, vec![submit; 4]);
    }

    #[test]
    fn option_shift_q_closes_the_focused_panel_by_every_path() {
        let close = Some("Layout(Close)".to_owned());
        let sent = sent_by_every_path(&press("q", alt(true)));
        assert_eq!(sent, vec![close; 4]);
    }

    #[test]
    fn option_shift_return_is_left_alone_by_every_path() {
        let event = named(Named::Enter, alt(true));
        assert_eq!(sent_by_every_path(&event), vec![None; 4], "{event:?}");
    }
}
