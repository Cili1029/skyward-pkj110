//! The reboot page and the fastboot page: where the phone leaves for, and
//! how fastboot stands.

use super::*;

pub(super) const RETURN_FRAME_MS: u64 = 40;

/// Where the reboot page sends the device, in the order it lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    System,
    Recovery,
    Fastboot,
    Bootloader,
    Edl,
    PowerOff,
}

pub const TARGETS: [Target; 6] = [Target::System, Target::Recovery, Target::Fastboot, Target::Bootloader, Target::Edl, Target::PowerOff];

/// Where the fastboot page goes, in the order it lists them: the volume
/// keys move between them and the power key takes one.
pub const FASTBOOT_CHOICES: [(Text, Action); 4] = [
    (texts::installed::REBOOT_TO_SYSTEM, Action::RebootTo(Target::System)),
    (texts::afterwards::ENTER_RECOVERY, Action::EnterRecovery),
    (texts::fastboot::REBOOT_TO_BOOTLOADER, Action::RebootTo(Target::Bootloader)),
    (texts::reboot::target::POWER_OFF, Action::RebootTo(Target::PowerOff)),
];

/// How far a computer has the USB port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsbLink {
    /// No cable, or nothing answering at its other end.
    Unplugged,
    /// Plugged in, with the computer still setting the port up.
    Connecting,
    /// Set up by the computer, which can send commands.
    Connected,
}

/// Fastboot as its page shows it: whether the phone's fastbootd runs and
/// how far a computer has the port, as the runtime last read them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fastboot {
    pub running: bool,
    pub link: UsbLink,
}

/// What the fastboot page shows on the way back to Recovery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FastbootReturn {
    SwitchingUsb,
    Preparing,
    Failed(String),
}

impl FastbootReturn {
    pub(crate) fn step(&self) -> Option<Text> {
        match self {
            Self::SwitchingUsb => Some(texts::installing::SWITCHING_USB),
            Self::Preparing => Some(texts::fastboot::PREPARING_PARTITIONS),
            Self::Failed(_) => None,
        }
    }
}

impl App {
    pub(super) fn return_step(&self) -> Option<Text> {
        self.state.fastboot_return.as_ref().and_then(FastbootReturn::step)
    }

    /// The runtime read whether fastbootd runs and how far a computer has
    /// the port: keep it and show it if it changed.
    pub fn set_fastboot(&mut self, running: bool, link: UsbLink) {
        let now = Fastboot { running, link };
        if self.state.fastboot != now {
            self.state.fastboot = now;
            self.refresh();
        }
    }

    /// Show the return on the fastboot page, even if the panel was dark
    /// when the computer requested it.
    pub fn begin_fastboot_return(&mut self, now: u64) {
        if self.return_step().is_some() {
            return;
        }
        self.drag = Drag::Idle;
        self.chord = None;
        self.drop_button();
        self.end_charging();
        self.wake(now);
        self.curtain.jump(true);
        let scroll = if self.screen() == Screen::Fastboot { self.top().1 } else { 0.0 };
        *self.top_mut() = (Screen::Fastboot, scroll, Focus::Unset);
        self.settle_page();
        self.set_fastboot_return(FastbootReturn::SwitchingUsb);
    }

    pub fn set_fastboot_return(&mut self, stage: FastbootReturn) {
        self.state.fastboot_return = Some(stage);
        self.refresh();
    }

    /// Fastboot has stopped and the recovery is up: its pages start again
    /// from the home page, which nothing can go back from to fastboot.
    pub fn enter_recovery(&mut self) {
        self.state.fastboot_return = None;
        self.go_home();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn swiping_the_knob_reboots_to_the_chosen_target() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Reboot, W, H, PPD);
        tap(&mut app, &f, &i, Action::RebootTarget(3));
        let track = app.frame(&f, &i).hits.iter().find(|h| h.action == Action::Confirm(Confirm::Reboot)).unwrap().rect;
        let y = track.centre().1;
        app.touch(Touch::Down(track.x + track.h / 2.0, y), &f, 0);
        app.touch(Touch::Move(track.x + track.w / 2.0, y), &f, 0);
        app.touch(Touch::Move(track.x + track.w, y), &f, 0);
        let fx = app.touch(Touch::Up, &f, 0);
        assert_eq!(fx, vec![Effect::Reboot(Target::Bootloader)]);
        assert_eq!(app.state.confirm, 0.0, "the knob springs back");
    }

    #[test]
    fn letting_go_halfway_does_not_reboot() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Reboot, W, H, PPD);
        let track = app.frame(&f, &i).hits.iter().find(|h| h.action == Action::Confirm(Confirm::Reboot)).unwrap().rect;
        let y = track.centre().1;
        app.touch(Touch::Down(track.x + track.h / 2.0, y), &f, 0);
        app.touch(Touch::Move(track.x + track.w / 2.0, y), &f, 0);
        assert!(app.touch(Touch::Up, &f, 0).is_empty());
    }

    #[test]
    fn fastboot_is_chosen_and_restarted_to_like_any_target() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Reboot, W, H, PPD);
        let fastboot = TARGETS.iter().position(|t| *t == Target::Fastboot).unwrap();
        tap(&mut app, &f, &i, Action::RebootTarget(fastboot));
        assert_eq!(app.state.reboot, fastboot);
        assert_eq!(swipe(&mut app, &f, &i, Confirm::Reboot), vec![Effect::Reboot(Target::Fastboot)]);
    }

    #[test]
    fn the_fastboot_page_is_worked_with_the_keys() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Fastboot, W, H, PPD);
        let choice = |k: usize| Some(Stop::Hit(FASTBOOT_CHOICES[k].1));
        assert_eq!(lit(&mut app, &f, &i), choice(0), "the first choice is lit as the page opens");
        assert!(press(&mut app, Key::VolumeDown, 0).is_empty());
        assert_eq!(lit(&mut app, &f, &i), choice(1), "down moves to the next choice");
        assert!(app.key(Key::Power, 0).is_empty(), "power takes it as it comes up");
        assert_eq!(app.key_up(Key::Power, 0), vec![Effect::EnterRecovery]);
        assert!(app.display_on(), "power leaves the panel on here");
        press(&mut app, Key::VolumeUp, 0);
        press(&mut app, Key::VolumeUp, 0);
        assert_eq!(lit(&mut app, &f, &i), choice(FASTBOOT_CHOICES.len() - 1), "up from the first goes round to the last");
        assert_eq!(press(&mut app, Key::Power, 0), vec![Effect::Reboot(Target::PowerOff)]);
        assert_eq!(tap(&mut app, &f, &i, Action::RebootTo(Target::Bootloader)), vec![Effect::Reboot(Target::Bootloader)], "a touch takes a choice too");
        assert!(press(&mut app, Key::Back, 0).is_empty());
        assert_eq!(app.screen(), Screen::Fastboot, "there is nothing to go back to");
    }

    #[test]
    fn the_recovery_comes_up_from_fastboot_at_the_home_page() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Fastboot, W, H, PPD);
        app.frame(&f, &i);
        app.enter_recovery();
        assert_eq!(app.screen(), Screen::Home);
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::Home, "fastboot is not behind it");
        assert_eq!(lit(&mut app, &f, &i), Some(Stop::Hit(Action::Open(Screen::Search))), "the keys go on working the pages");
        app.touch(Touch::Down(W as f32 / 2.0, 200.0), &f, 0);
        app.touch(Touch::Up, &f, 0);
        assert_eq!(press(&mut app, Key::Power, 0), vec![Effect::Ticks]);
        assert!(!app.display_on(), "with the light put out, power turns the panel off");
    }

    #[test]
    fn fastboot_and_recovery_can_start_without_key_focus_when_touch_is_available() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Fastboot, W, H, PPD);
        app.prefer_touch();
        assert!(!app.keys);
        app.frame(&f, &i);
        press(&mut app, Key::VolumeDown, 0);
        assert!(app.keys);
        assert_eq!(lit(&mut app, &f, &i), Some(Stop::Hit(FASTBOOT_CHOICES[0].1)));

        app.enter_recovery();
        app.prefer_touch();
        assert_eq!(app.screen(), Screen::Home);
        assert!(!app.keys);
    }

    #[test]
    fn a_fastboot_return_wakes_the_panel_and_presents_no_actions_until_it_ends() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Fastboot, W, H, PPD);
        app.sleep(0);
        app.begin_fastboot_return(1);
        assert!(app.display_on());
        assert!(app.frame(&f, &i).hits.is_empty());

        app.set_fastboot_return(FastbootReturn::Preparing);
        app.begin_fastboot_return(2);
        assert_eq!(app.state.fastboot_return, Some(FastbootReturn::Preparing));
        assert!(app.frame(&f, &i).hits.is_empty());

        app.set_fastboot_return(FastbootReturn::Failed("USB timed out".into()));
        assert!(app.frame(&f, &i).hits.iter().any(|h| h.action == Action::EnterRecovery));
    }

    #[test]
    fn the_spinner_moves_above_the_unchanged_fastboot_menu_until_recovery_is_ready() {
        let (f, i) = (fonts(), info());
        let (w, h) = (400, 840);
        let mut app = App::new(Screen::Fastboot, w, h, 1.0);
        app.prefer_touch();
        let (x, y) = spot(&mut app, &f, &i, Action::RebootTo(Target::PowerOff));
        let mut before = Canvas::new(w, h);
        app.compose(&mut before, &f, &i, "12:00", 0);
        let mut frame = Canvas::new(w, h);
        app.begin_fastboot_return(100);
        app.compose(&mut frame, &f, &i, "12:00", 100);
        let below_overlay = (100 * w * 4) as usize;
        assert_eq!(before.data[below_overlay..], frame.data[below_overlay..], "the menu remains on screen");
        let initial = frame.data[..below_overlay].to_vec();
        assert_ne!(initial[..], before.data[..below_overlay]);
        assert!(app.take_dirty());
        assert!(app.tick(101).is_empty());
        assert!(!app.take_dirty(), "no redraw before the next animation frame");
        let next = app.deadline(101).unwrap();
        assert!(next > 101 && next <= 101 + RETURN_FRAME_MS);
        app.tick(next);
        assert!(app.take_dirty());
        app.compose(&mut frame, &f, &i, "12:00", next);
        assert_ne!(initial[..], frame.data[..below_overlay], "the spinner advanced");
        assert!(app.touch(Touch::Down(x, y), &f, next).is_empty());
        assert!(app.touch(Touch::Up, &f, next).is_empty());
        assert!(press(&mut app, Key::Power, next).is_empty());
        app.tick(3_600_000);
        assert!(app.display_on(), "even a slow return keeps its progress visible");
        app.enter_recovery();
        assert_eq!(app.screen(), Screen::Home);
        assert!(app.return_step().is_none());
    }
}
