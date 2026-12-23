//! Keys and taps nobody would press in this order, on screens of odd sizes: nothing may panic.
//! `MONKEY_SEED` and `MONKEY_STEPS` run other and longer ones.

use super::*;

/// SplitMix64: the same presses for the same seed.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn of<T: Copy>(&mut self, all: &[T]) -> T {
        all[usize::try_from(self.next() % all.len() as u64).unwrap()]
    }

    fn below(&mut self, n: u16) -> u16 {
        u16::try_from(self.next() % u64::from(n.max(1))).unwrap()
    }
}

const KEYS: [KeyCode; 17] = [
    KeyCode::Enter,
    KeyCode::Enter,
    KeyCode::Esc,
    KeyCode::Up,
    KeyCode::Down,
    KeyCode::Down,
    KeyCode::Left,
    KeyCode::Right,
    KeyCode::Tab,
    KeyCode::BackTab,
    KeyCode::Backspace,
    KeyCode::Delete,
    KeyCode::Home,
    KeyCode::End,
    KeyCode::PageUp,
    KeyCode::PageDown,
    KeyCode::F(1),
];

const SIZES: [(u16, u16); 9] = [(110, 30), (80, 24), (60, 12), (40, 10), (20, 5), (200, 60), (1, 1), (3, 40), (120, 2)];

fn from_env(name: &str, otherwise: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(otherwise)
}

pub async fn plays(app: &mut App, inputs: &mut Inputs) {
    let mut dice = Dice(from_env("MONKEY_SEED", 1));
    let mut size = SIZES[0];
    let mut last = std::collections::VecDeque::new();
    for step in 0..from_env("MONKEY_STEPS", 600) {
        if dice.below(12) == 0 {
            size = dice.of(&SIZES);
        }
        let what = match dice.below(10) {
            0..=2 => {
                let (x, y) = (dice.below(size.0), dice.below(size.1));
                let kind = dice.of(&[
                    MouseEventKind::Down(MouseButton::Left),
                    MouseEventKind::Up(MouseButton::Left),
                    MouseEventKind::Drag(MouseButton::Left),
                    MouseEventKind::ScrollDown,
                    MouseEventKind::ScrollUp,
                    MouseEventKind::Down(MouseButton::Right),
                ]);
                app.on_mouse(mouse(kind, x, y));
                format!("{kind:?} at {x},{y}")
            }
            3..=5 => {
                let (code, with) =
                    (dice.of(&KEYS), dice.of(&[KeyModifiers::NONE, KeyModifiers::NONE, KeyModifiers::SHIFT]));
                app.on_key(&KeyEvent::new(code, with));
                format!("{with:?} {code:?}")
            }
            _ => {
                // Every printable character, and one of two columns that is several bytes.
                let c = char::from_u32(u32::from(dice.below(96)) + 32).filter(|c| *c != '\u{7f}').unwrap_or('漢');
                let with = if dice.below(12) == 0 { KeyModifiers::CONTROL } else { KeyModifiers::NONE };
                app.on_key(&KeyEvent::new(KeyCode::Char(c), with));
                format!("{with:?} {c:?}")
            }
        };
        last.push_back(what);
        if last.len() > 25 {
            last.pop_front();
        }
        app.quit = false;
        app.on_tick();
        if std::env::var_os("MONKEY_LOUD").is_some() {
            println!("{step} {size:?} {}", last.back().unwrap());
        }
        let mut term = Terminal::new(TestBackend::new(size.0, size.1)).unwrap();
        term.draw(|f| chorus_tui::ui::draw(f, app)).unwrap();
        // What the presses asked for arrives between them, or late.
        let wait = Duration::from_millis(u64::from(dice.below(4) / 3 * 5));
        while let Ok(Some(ev)) = tokio::time::timeout(wait, inputs.events.recv()).await {
            app.on_event(ev);
        }
        if inputs.streams.snapshots.has_changed().unwrap() {
            app.on_snapshot(inputs.streams.snapshots.borrow_and_update().clone());
        }
        if inputs.streams.sync.has_changed().unwrap() {
            app.on_sync(*inputs.streams.sync.borrow_and_update());
        }
    }
}
