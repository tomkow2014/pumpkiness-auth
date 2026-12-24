use super::*;
use crate::config::CaptchaMode;

pub const PROMPT: &str = "Enter the four digits with /captcha <code>.";
pub const TIMEOUT: &str = "CAPTCHA timed out. Please reconnect.";
const FAILED: &str = "Too many incorrect CAPTCHA answers. Please reconnect.";
const UNAVAILABLE: &str = "CAPTCHA unavailable. Please reconnect.";

// Each row uses three bits. Render identical-width cells in both chat and dialogs.
// The client receives the picture, never a text field containing the answer.
const GLYPHS: [[u8; 5]; 10] = [
    [7, 5, 5, 5, 7],
    [2, 6, 2, 2, 7],
    [7, 1, 7, 4, 7],
    [7, 1, 7, 1, 7],
    [5, 5, 7, 1, 1],
    [7, 4, 7, 1, 7],
    [7, 4, 7, 5, 7],
    [7, 1, 2, 2, 2],
    [7, 5, 7, 5, 7],
    [7, 5, 7, 1, 7],
];

pub struct Challenge {
    answer: [u8; 4],
    offsets: [u8; 4],
    pub remaining: u8,
}

impl Challenge {
    fn new(remaining: u8) -> Result<Self, &'static str> {
        let mut bytes = [0u8; 8];
        getrandom::fill(&mut bytes).map_err(|_| UNAVAILABLE)?;
        let mut answer = [0; 4];
        let mut offsets = [0; 4];
        for i in 0..4 {
            answer[i] = b'0' + bytes[i] % 10;
            offsets[i] = bytes[i + 4] % 3;
        }
        Ok(Self {
            answer,
            offsets,
            remaining,
        })
    }

    pub fn picture(&self) -> String {
        let mut image = String::new();
        for y in 0..7usize {
            if y > 0 {
                image.push('\n');
            }
            for (i, digit) in self.answer.iter().enumerate() {
                if i > 0 {
                    image.push('░');
                }
                let row = y.wrapping_sub(self.offsets[i] as usize);
                let bits = GLYPHS[(digit - b'0') as usize]
                    .get(row)
                    .copied()
                    .unwrap_or(0);
                for mask in [4, 2, 1] {
                    image.push(if bits & mask != 0 { '█' } else { '░' });
                }
            }
        }
        image
    }
}

pub enum Answer {
    Passed,
    Invalid,
    Retry(u8),
    Disconnect(&'static str),
    Message(&'static str),
}

impl State {
    // Decide once on admission, after reconnect and capacity checks.
    pub(super) fn issue_captcha(
        &mut self,
        id: u32,
        attack: bool,
        now: Instant,
    ) -> Result<(), &'static str> {
        let c = &self.config.antibot.captcha;
        if c.mode == CaptchaMode::Off || (c.mode == CaptchaMode::Attack && !attack) {
            return Ok(());
        }
        let Some((_, seconds)) = self.waiting.get_mut(&id) else {
            return Ok(());
        };
        let challenge = Challenge::new(c.attempts).inspect_err(|_| {
            self.deadlines.insert(id, now);
        })?;
        self.captchas.insert(id, challenge);
        *seconds = c.timeout_seconds;
        self.deadlines
            .insert(id, now + Duration::from_secs((*seconds).into()));
        Ok(())
    }

    pub(super) fn resume_wait(&mut self, id: u32, registered: bool, now: Instant) {
        self.deadlines.remove(&id);
        self.start_wait(id, registered, now);
        if let Some(bar) = self.bars.get_mut(&id) {
            *bar = u64::MAX;
        }
    }

    pub fn answer_captcha(&mut self, id: u32, answer: &str, now: Instant) -> Answer {
        let expired = self.expired(id, now);
        let Some(challenge) = self.captchas.get_mut(&id) else {
            return Answer::Message("No CAPTCHA is pending.");
        };
        if expired {
            return Answer::Disconnect(TIMEOUT);
        }
        if answer.len() != 4 || !answer.bytes().all(|b| b.is_ascii_digit()) {
            return Answer::Invalid;
        }
        self.visuals.forms.remove(&id);
        if answer.as_bytes() == challenge.answer {
            self.captchas.remove(&id);
            self.resume_wait(id, self.waiting[&id].0, now);
            return Answer::Passed;
        }
        let left = challenge.remaining - 1;
        if left == 0 {
            self.deadlines.insert(id, now);
            return Answer::Disconnect(FAILED);
        }
        let Ok(mut next) = Challenge::new(left) else {
            self.deadlines.insert(id, now);
            return Answer::Disconnect(UNAVAILABLE);
        };
        if next.answer == challenge.answer {
            next.answer[0] = b'0' + (next.answer[0] - b'0' + 1) % 10;
        }
        *challenge = next;
        Answer::Retry(left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenges_are_bound_to_admission_and_do_not_authenticate() {
        let dir = std::env::temp_dir().join(format!("pea-captcha-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut state = State::load(dir.clone()).unwrap();
        let now = Instant::now();
        state.config.antibot.captcha.mode = CaptchaMode::Always;
        state.config.antibot.captcha.attempts = 2;
        state.join(1, "Sam", now);
        state.issue_captcha(1, false, now).unwrap();
        let deadline = state.deadlines[&1];
        assert_eq!(deadline, now + Duration::from_secs(45));
        assert!(
            state
                .begin(
                    1,
                    "Sam",
                    "id".into(),
                    "register test-only-456 test-only-456",
                    now
                )
                .is_err()
        );
        assert!(state.accounts.is_empty());
        let wrong = if state.captchas[&1].answer == *b"0000" {
            "1111"
        } else {
            "0000"
        };
        assert!(matches!(
            state.answer_captcha(1, wrong, now),
            Answer::Retry(1)
        ));
        assert_eq!(state.deadlines[&1], deadline);
        state.captchas.get_mut(&1).unwrap().answer = *b"0123";
        assert!(matches!(
            state.answer_captcha(2, "0123", now),
            Answer::Message(_)
        ));
        assert!(matches!(
            state.answer_captcha(1, "0123", now),
            Answer::Passed
        ));
        assert!(!state.signed_in(1));
        assert!(matches!(
            state.answer_captcha(1, "0123", now),
            Answer::Message(_)
        ));
        assert_eq!(
            state.deadlines[&1],
            now + Duration::from_secs(state.config.timeouts.register_seconds.into())
        );
        state
            .authenticate(
                1,
                "Sam",
                "id".into(),
                "register test-only-456 test-only-456",
                now,
            )
            .unwrap();
        assert!(state.signed_in(1));
        state.join(1, "Sam", now);
        state.issue_captcha(1, false, now).unwrap();
        assert!(
            state
                .begin(1, "Sam", "id".into(), "l test-only-456", now)
                .is_err()
        );
        let code = state.captchas[&1].answer;
        assert!(matches!(
            state.answer_captcha(1, std::str::from_utf8(&code).unwrap(), deadline),
            Answer::Disconnect(TIMEOUT)
        ));
        state.leave(1, "Sam", None, now);
        assert!(state.captchas.is_empty());
        state.config.antibot.captcha.attempts = 1;
        state.join(1, "Sam", now);
        state.issue_captcha(1, false, now).unwrap();
        state.captchas.get_mut(&1).unwrap().answer = *b"1234";
        assert!(matches!(
            state.answer_captcha(1, "0000", now),
            Answer::Disconnect(FAILED)
        ));
        assert!(matches!(
            state.answer_captcha(1, "1234", now),
            Answer::Disconnect(_)
        ));
        drop(state);
        fs::remove_dir_all(dir).unwrap();
    }
}
