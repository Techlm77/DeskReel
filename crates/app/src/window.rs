//! The window: choose a file, where it goes and how it fits; pause, stop, start at login.
//!
//! It shows what the service says and asks for changes. It keeps nothing itself, so it is right
//! again after any change from outside, and closing it changes nothing.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;

use adw::prelude::*;
use deskreel_core::names::APP_ID;
use deskreel_core::status::{MonitorStatus, State, Status};
use deskreel_core::wallpaper::{FILM_ENDINGS, Fit, PICTURE_ENDINGS};
use futures_lite::StreamExt;
use gtk::{gio, glib};

use crate::commands::file_name;
use crate::service::{self, ControlProxy, words};

const FITS: [&str; 3] = ["Fill the screen", "Show all of it", "Stretch"];

pub fn open() -> ExitCode {
    // the bus name that goes with this id is the service's, so the window must not ask for it
    let flags = gio::ApplicationFlags::NON_UNIQUE;
    let app = adw::Application::builder().application_id(APP_ID).flags(flags).build();
    app.connect_activate(|app| {
        let window = Window::new(app);
        window.follow();
        window.window.present();
    });
    match app.run_with_args::<&str>(&[]).get() {
        0 => ExitCode::SUCCESS,
        code => ExitCode::from(code),
    }
}

struct Window {
    window: adw::ApplicationWindow,
    banner: adw::Banner,
    place: adw::ComboRow,
    file: adw::ActionRow,
    choose: gtk::Button,
    fit: adw::ComboRow,
    pause: adw::SwitchRow,
    login: adw::SwitchRow,
    state: gtk::Label,
    stop: gtk::Button,
    start: gtk::Button,
    busy: gtk::Spinner,
    status: RefCell<Status>,
    /// The widgets are being set to what the service says: their signals are not the user's.
    filling: Cell<bool>,
    connection: RefCell<Option<zbus::Connection>>,
}

/// What the user asked for.
enum Ask {
    Set { file: PathBuf, monitor: String, fit: Fit },
    Pause(bool),
    Login(bool),
    Stop,
    Start,
}

impl Window {
    fn new(app: &adw::Application) -> Rc<Self> {
        let place = adw::ComboRow::builder().title("Show on").build();
        let choose = gtk::Button::builder().label("Choose…").valign(gtk::Align::Center).build();
        let file = adw::ActionRow::builder().title("Video or picture").subtitle("None chosen yet").build();
        file.set_subtitle_lines(2);
        file.add_suffix(&choose);
        file.set_activatable_widget(Some(&choose));
        let fit = adw::ComboRow::builder().title("Positioning").model(&gtk::StringList::new(&FITS)).build();
        let what = adw::PreferencesGroup::new();
        for row in [place.upcast_ref::<gtk::Widget>(), file.upcast_ref(), fit.upcast_ref()] {
            what.add(row);
        }
        let pause = adw::SwitchRow::builder().title("Pause").build();
        let login = adw::SwitchRow::builder().title("Start at login").build();
        let how = adw::PreferencesGroup::new();
        how.add(&pause);
        how.add(&login);

        let state = gtk::Label::builder().wrap(true).justify(gtk::Justification::Center).build();
        state.add_css_class("dim-label");
        let busy = gtk::Spinner::new();
        let stop = gtk::Button::with_label("Stop");
        stop.set_tooltip_text(Some("Bring your old wallpaper back. DeskReel remembers your choice."));
        let start = gtk::Button::with_label("Start");
        start.add_css_class("suggested-action");
        let buttons = gtk::Box::builder().halign(gtk::Align::Center).spacing(12).build();
        for button in [&stop, &start] {
            button.add_css_class("pill");
            buttons.append(button);
        }
        let line = gtk::Box::builder().halign(gtk::Align::Center).spacing(8).build();
        line.append(&busy);
        line.append(&state);

        let content = gtk::Box::new(gtk::Orientation::Vertical, 24);
        for side in ["margin-top", "margin-bottom", "margin-start", "margin-end"] {
            content.set_property(side, 24);
        }
        content.append(&what);
        content.append(&how);
        content.append(&line);
        content.append(&buttons);
        let clamp = adw::Clamp::builder().maximum_size(560).child(&content).build();
        let scroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&clamp).build();
        let banner = adw::Banner::new("");
        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        view.add_top_bar(&banner);
        view.set_content(Some(&scroll));
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("DeskReel")
            .default_width(520)
            .default_height(580)
            .content(&view)
            .build();

        let this = Rc::new(Window {
            window,
            banner,
            place,
            file,
            choose,
            fit,
            pause,
            login,
            state,
            stop,
            start,
            busy,
            status: RefCell::default(),
            filling: Cell::new(false),
            connection: RefCell::default(),
        });
        this.connect();
        this.fill(&Status::default());
        this
    }

    /// What each widget asks for. The window holds the widgets, so they hold it only weakly.
    fn connect(self: &Rc<Self>) {
        let on = |work: fn(&Rc<Window>)| {
            let weak = Rc::downgrade(self);
            move || {
                if let Some(this) = weak.upgrade().filter(|this| !this.filling.get()) {
                    work(&this);
                }
            }
        };
        let work = on(Window::choose_file);
        self.choose.connect_clicked(move |_| work());
        let work = on(|this| this.ask(Ask::Stop));
        self.stop.connect_clicked(move |_| work());
        let work = on(|this| this.ask(Ask::Start));
        self.start.connect_clicked(move |_| work());
        let work = on(|this| this.ask(Ask::Pause(this.pause.is_active())));
        self.pause.connect_active_notify(move |_| work());
        let work = on(|this| this.ask(Ask::Login(this.login.is_active())));
        self.login.connect_active_notify(move |_| work());
        let work = on(|this| {
            let status = this.status.borrow().clone();
            this.fill(&status);
        });
        self.place.connect_selected_notify(move |_| work());
        let work = on(|this| {
            if let Some(file) = this.current().and_then(|m| m.wallpaper).map(|w| w.file) {
                this.ask(Ask::Set { file, monitor: this.monitor(), fit: this.chosen_fit() });
            }
        });
        self.fit.connect_selected_notify(move |_| work());
    }

    /// Listen to the service for as long as the window is open.
    fn follow(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let window = self.window.clone();
        glib::spawn_future_local(async move {
            let connection = match service::connect().await {
                Ok(connection) => connection,
                Err(words) => {
                    if let Some(this) = weak.upgrade() {
                        this.say(&words);
                    }
                    return;
                }
            };
            let Some(this) = weak.upgrade() else { return };
            this.connection.replace(Some(connection.clone()));
            this.refresh().await;
            drop(this);
            // a proxy of its own: it goes on listening when the service ends and comes again
            let Ok(control) = ControlProxy::new(&connection).await else { return };
            let Ok(mut changes) = control.receive_changed().await else { return };
            while changes.next().await.is_some() {
                let Some(this) = weak.upgrade() else { break };
                this.refresh().await;
            }
        });
        // the window lives as long as the application shows it
        let this = RefCell::new(Some(self.clone()));
        window.connect_destroy(move |_| drop(this.take()));
    }

    async fn refresh(&self) {
        let Some(connection) = self.connection.borrow().clone() else { return };
        let answer = match service::control(&connection).await {
            Ok(control) => service::status(&control).await,
            Err(words) => Err(words),
        };
        match answer {
            Ok(status) => self.fill(&status),
            Err(words) => self.say(&words),
        }
    }

    fn say(&self, words: &str) {
        self.banner.set_title(words);
        self.banner.set_revealed(!words.is_empty());
    }

    /// Show what the service says.
    fn fill(&self, status: &Status) {
        self.filling.set(true);
        let old: Vec<_> = self.status.borrow().monitors.iter().map(|m| m.monitor.name.clone()).collect();
        let new: Vec<_> = status.monitors.iter().map(|m| m.monitor.name.clone()).collect();
        if old != new || self.place.model().is_none() {
            let list = gtk::StringList::new(&["All monitors"]);
            for monitor in &status.monitors {
                list.append(&monitor_words(monitor));
            }
            self.place.set_model(Some(&list));
        }
        self.place.set_visible(status.monitors.len() > 1);
        self.status.replace(status.clone());

        let wallpaper = self.current().and_then(|m| m.wallpaper);
        self.file.set_subtitle(&match &wallpaper {
            Some(w) => glib::markup_escape_text(&file_name(&w.file)).to_string(),
            None => "None chosen yet".into(),
        });
        self.fit.set_sensitive(wallpaper.is_some());
        let fit = wallpaper.map_or(Fit::default(), |w| w.fit);
        self.fit.set_selected(Fit::ALL.iter().position(|f| *f == fit).unwrap_or(0) as u32);

        let running = matches!(status.state, State::Playing | State::Paused);
        self.pause.set_sensitive(running);
        self.pause.set_active(status.state == State::Paused);
        self.login.set_active(status.starts_at_login);
        self.login.set_sensitive(!status.plasma);
        self.login.set_subtitle(if status.plasma {
            "Plasma does this by itself while DeskReel is its wallpaper."
        } else {
            ""
        });
        self.stop.set_visible(running || status.state == State::Trouble);
        self.start.set_visible(!running && status.can_start);
        self.say(&status.words);
        self.state.set_text(match status.state {
            State::Nothing if status.can_start => "Stopped. Your old wallpaper is shown.",
            State::Nothing => "Choose a video or a picture for your desktop.",
            State::Playing => "Playing",
            State::Paused => "Paused",
            State::Trouble => "Not shown",
        });
        self.filling.set(false);
    }

    /// The monitor that is chosen in the list; for "all" the first one speaks for them.
    fn current(&self) -> Option<MonitorStatus> {
        let status = self.status.borrow();
        let at = (self.place.selected() as usize).saturating_sub(1);
        status.monitors.get(at).cloned()
    }

    /// The name of the monitor in the list, or nothing for all of them.
    fn monitor(&self) -> String {
        match self.place.selected() {
            0 | gtk::INVALID_LIST_POSITION => String::new(),
            _ => self.current().map(|m| m.monitor.name).unwrap_or_default(),
        }
    }

    fn chosen_fit(&self) -> Fit {
        Fit::ALL.get(self.fit.selected() as usize).copied().unwrap_or_default()
    }

    fn choose_file(self: &Rc<Self>) {
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        let filter = |name: &str, endings: &[&str]| {
            let filter = gtk::FileFilter::new();
            filter.set_name(Some(name));
            endings.iter().for_each(|ending| filter.add_suffix(ending));
            filter
        };
        let both = [&FILM_ENDINGS[..], &PICTURE_ENDINGS[..]].concat();
        filters.append(&filter("Videos and pictures", &both));
        let all = gtk::FileFilter::new();
        all.set_name(Some("All files"));
        all.add_pattern("*");
        filters.append(&all);
        let dialog = gtk::FileDialog::builder().title("Choose a video or a picture").filters(&filters).build();
        if let Some(folder) =
            self.current().and_then(|m| m.wallpaper).and_then(|w| w.file.parent().map(ToOwned::to_owned))
        {
            dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
        } else if let Some(folder) = glib::user_special_dir(glib::UserDirectory::Videos) {
            dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
        }
        let this = self.clone();
        glib::spawn_future_local(async move {
            match dialog.open_future(Some(&this.window)).await {
                Ok(file) => match file.path() {
                    Some(file) => this.ask(Ask::Set { file, monitor: this.monitor(), fit: this.chosen_fit() }),
                    None => this.say("This file is not on your computer. Please copy it here first."),
                },
                // closing the dialog without a choice is a choice too
                Err(e) if e.matches(gtk::DialogError::Dismissed) || e.matches(gtk::DialogError::Cancelled) => {}
                Err(e) => this.say(&format!("The file dialog does not open: {e}.")),
            }
        });
    }

    /// Ask the service for something, and show what came of it.
    fn ask(self: &Rc<Self>, what: Ask) {
        let this = self.clone();
        glib::spawn_future_local(async move {
            this.busy.start();
            this.say("");
            let done = this.ask_service(&what).await;
            this.busy.stop();
            this.refresh().await;
            if let Err(words) = done {
                this.say(&words);
            }
        });
    }

    async fn ask_service(&self, what: &Ask) -> Result<(), String> {
        let connection = self.connection.borrow().clone();
        let connection = match connection {
            Some(connection) => connection,
            None => service::connect().await?,
        };
        let control = service::control(&connection).await?;
        match what {
            Ask::Set { file, monitor, fit } => {
                let file = file.to_str().ok_or("The file's name cannot be read. Please give it a simpler name.")?;
                control.set(file, monitor, &fit.to_string()).await
            }
            Ask::Pause(true) => control.pause().await,
            Ask::Pause(false) => control.resume().await,
            Ask::Login(wanted) => control.start_at_login(*wanted).await,
            Ask::Stop => control.stop().await,
            Ask::Start => control.start().await,
        }
        .map_err(words)
    }
}

fn monitor_words(status: &MonitorStatus) -> String {
    let monitor = &status.monitor;
    match monitor.description.as_str() {
        "" => monitor.name.clone(),
        description if description.contains(&monitor.name) => description.to_owned(),
        description => format!("{description} ({})", monitor.name),
    }
}
