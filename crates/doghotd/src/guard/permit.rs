//! A permission that outlives the action that asked for it: the person answers
//! when they can, and the agent repeats the same action.
use std::time::{Duration, Instant};

pub(crate) const LASTS: Duration = Duration::from_secs(10 * 60);

pub(crate) type Point = (i32, i32);

/// How the agent named a place: an element of the view or a point.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Aim {
    Element(u32),
    Point(i32, i32),
    /// Whatever has the keyboard.
    Focus,
}

/// What the agent asked for.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Gesture {
    pub action: &'static str,
    pub button: u8,
    pub count: u64,
    pub from: Aim,
    pub to: Option<Aim>,
    /// What else was asked for: the key, the text or the credential.
    pub what: String,
}

/// Where a drag ends.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Drop {
    pub point: Point,
    pub node: i64,
    /// The load of the document there, which may be another frame's.
    pub document: String,
    pub names: String,
}

/// Everything a permission is tied to. Never logged: the address and the names
/// are kept as read.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Subject {
    /// Changes with the tab the agent is on and with every new browser.
    pub tab: u64,
    /// The load of the document and its full address.
    pub document: String,
    pub gesture: Gesture,
    pub point: Point,
    /// The element that gets the press. Its box and its names alone would let
    /// the next row of a list, scrolled into its place, pass for it.
    pub node: i64,
    pub drop: Option<Drop>,
    pub origin: String,
    pub names: String,
    /// What the field with the keyboard held, so that a page that rewrites it
    /// after the question is another question.
    pub value: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Pending,
    Approved,
    Rejected,
}

pub(crate) struct Permit {
    pub id: String,
    pub subject: Subject,
    pub state: State,
    pub until: Instant,
}

/// There is one permission at most: asking for anything else voids it.
#[derive(Default)]
pub(crate) struct Slot(Option<Permit>);

impl Slot {
    fn live(&mut self, now: Instant) -> Option<&mut Permit> {
        if self.0.as_ref().is_some_and(|permit| permit.until <= now) {
            self.0 = None;
        }
        self.0.as_mut()
    }

    /// The point already asked about, so that repeating the action means the
    /// same spot even though elements are not clicked at a fixed one.
    pub fn points(
        &mut self,
        tab: u64,
        gesture: &Gesture,
        now: Instant,
    ) -> Option<(Point, Option<Point>)> {
        let subject = &self.live(now)?.subject;
        (subject.tab == tab && subject.gesture == *gesture)
            .then(|| (subject.point, subject.drop.as_ref().map(|d| d.point)))
    }

    pub fn void(&mut self) {
        self.0 = None;
    }

    /// Voids anything but a question about this same gesture.
    pub fn keep_only(&mut self, tab: u64, gesture: &Gesture) {
        if let Some(permit) = &self.0 {
            if permit.subject.tab != tab || permit.subject.gesture != *gesture {
                self.0 = None;
            }
        }
    }

    pub fn holds(&mut self, subject: &Subject, now: Instant) -> bool {
        self.live(now).is_some_and(|p| p.subject == *subject)
    }

    /// The answer so far for `subject`, asking anew when nothing matches it.
    pub fn ask(
        &mut self,
        subject: &Subject,
        now: Instant,
        new_id: impl FnOnce() -> Result<String, String>,
    ) -> Result<(State, &Permit), String> {
        if !self.holds(subject, now) {
            self.0 = Some(Permit {
                id: new_id()?,
                subject: subject.clone(),
                state: State::Pending,
                until: now + LASTS,
            });
        }
        let permit = self.0.as_ref().ok_or("approval_lost")?;
        Ok((permit.state, permit))
    }

    /// Uses up an approved permission for exactly `subject`.
    pub fn spend(&mut self, subject: &Subject, now: Instant) -> bool {
        let good = self
            .live(now)
            .is_some_and(|p| p.state == State::Approved && p.subject == *subject);
        if good {
            self.0 = None;
        }
        good
    }

    /// The person's answer, taken only while the question is open.
    pub fn resolve(&mut self, id: &str, approved: bool, now: Instant) -> bool {
        match self.live(now) {
            Some(permit) if permit.id == id && permit.state == State::Pending => {
                permit.state = if approved {
                    State::Approved
                } else {
                    State::Rejected
                };
                true
            }
            _ => false,
        }
    }

    pub fn waiting(&mut self, now: Instant) -> Option<&Permit> {
        self.live(now)
            .filter(|permit| permit.state == State::Pending)
            .map(|permit| &*permit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subject() -> Subject {
        Subject {
            tab: 1,
            document: "load-1 https://shop.test/cart".into(),
            gesture: Gesture {
                action: "click",
                button: 1,
                count: 1,
                from: Aim::Element(4),
                to: None,
                what: String::new(),
            },
            point: (50, 25),
            node: 70,
            drop: None,
            origin: "https://shop.test".into(),
            names: "Pay".into(),
            value: "10".into(),
        }
    }

    fn id(text: &str) -> impl FnOnce() -> Result<String, String> + '_ {
        move || Ok(text.to_owned())
    }

    fn state(slot: &mut Slot, subject: &Subject, now: Instant, new: &str) -> (State, String) {
        let (state, permit) = slot.ask(subject, now, id(new)).unwrap();
        (state, permit.id.clone())
    }

    fn approved(now: Instant) -> Slot {
        let mut slot = Slot::default();
        state(&mut slot, &subject(), now, "a");
        assert!(slot.resolve("a", true, now));
        slot
    }

    #[test]
    fn asking_again_keeps_the_same_question() {
        let (mut slot, now) = (Slot::default(), Instant::now());
        assert!(state(&mut slot, &subject(), now, "a") == (State::Pending, "a".into()));
        assert!(state(&mut slot, &subject(), now, "b") == (State::Pending, "a".into()));
        assert!(!slot.spend(&subject(), now));
    }

    #[test]
    fn an_approval_is_used_once() {
        let now = Instant::now();
        let mut slot = approved(now);
        assert!(slot.spend(&subject(), now));
        assert!(!slot.spend(&subject(), now));
        assert!(state(&mut slot, &subject(), now, "b") == (State::Pending, "b".into()));
    }

    #[test]
    fn an_approval_expires() {
        let now = Instant::now();
        let mut slot = approved(now);
        assert!(!slot.spend(&subject(), now + LASTS));
        assert!(!slot.resolve("a", true, now + LASTS));
    }

    #[test]
    fn a_rejection_stays_and_cannot_be_turned_around() {
        let (mut slot, now) = (Slot::default(), Instant::now());
        state(&mut slot, &subject(), now, "a");
        assert!(slot.resolve("a", false, now));
        assert!(!slot.resolve("a", true, now));
        assert!(state(&mut slot, &subject(), now, "b") == (State::Rejected, "a".into()));
        assert!(!slot.spend(&subject(), now));
    }

    #[test]
    fn any_difference_voids_the_approval() {
        let changes: [fn(&mut Subject); 12] = [
            |s| s.tab = 2,
            |s| s.document = "load-2 https://shop.test/cart".into(),
            |s| s.document = "load-1 https://shop.test/cart#other".into(),
            |s| s.names = "Pay all".into(),
            |s| s.point = (50, 80),
            |s| s.gesture.button = 3,
            |s| s.gesture.count = 2,
            |s| s.origin = "https://other.test".into(),
            |s| s.node = 71,
            |s| s.value = "1000".into(),
            |s| s.gesture.what = "password for 'other'".into(),
            |s| {
                s.drop = Some(Drop {
                    point: (5, 5),
                    node: 72,
                    document: "load-3".into(),
                    names: "Trash".into(),
                })
            },
        ];
        let now = Instant::now();
        for change in changes {
            let mut slot = approved(now);
            let mut other = subject();
            change(&mut other);
            assert!(!slot.spend(&other, now));
            assert!(state(&mut slot, &other, now, "b") == (State::Pending, "b".into()));
            // The first question is gone too.
            assert!(!slot.spend(&subject(), now));
        }
    }

    #[test]
    fn doing_something_else_voids_it() {
        let now = Instant::now();
        let mut slot = approved(now);
        slot.keep_only(1, &subject().gesture);
        assert!(slot.holds(&subject(), now));
        let mut other = subject().gesture;
        other.from = Aim::Element(9);
        slot.keep_only(1, &other);
        assert!(!slot.spend(&subject(), now));
        let mut slot = approved(now);
        slot.void();
        assert!(!slot.spend(&subject(), now));
    }

    #[test]
    fn the_point_is_remembered_for_the_same_gesture_only() {
        let now = Instant::now();
        let mut slot = approved(now);
        let gesture = subject().gesture;
        assert!(slot.points(1, &gesture, now) == Some(((50, 25), None)));
        assert!(slot.points(2, &gesture, now).is_none());
        let mut other = gesture.clone();
        other.from = Aim::Element(5);
        assert!(slot.points(1, &other, now).is_none());
    }
}
