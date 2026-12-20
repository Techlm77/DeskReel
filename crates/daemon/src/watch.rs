//! Who else has something to say: the lock screen, the computer going to sleep, and programs that
//! leave the bus. Each is waited for, never asked again and again.

use std::sync::mpsc::Sender;

use zbus::blocking::{Connection, MessageIterator, fdo::DBusProxy};
use zbus::zvariant::Value;

use crate::events::Event;

pub fn start(session: &Connection, events: &Sender<Event>) {
    let (session, for_session, for_system) = (session.clone(), events.clone(), events.clone());
    let watch = |name: &str, work: Box<dyn FnOnce() -> zbus::Result<()> + Send>| {
        let name = name.to_owned();
        std::thread::spawn(move || {
            if let Err(e) = work() {
                tracing::info!("{name} is not watched: {e}");
            }
        });
    };
    let at_end = events.clone();
    watch(
        "the session",
        Box::new(move || {
            let done = watch_session(&session, &for_session);
            // the messages only end with the bus, and a service without one is of no use
            let _ = at_end.send(Event::BusGone);
            done
        }),
    );
    watch("the lock screen", Box::new(move || watch_system(&for_system)));
}

/// Programs leaving the bus, and the screen savers that tell of locking there.
fn watch_session(connection: &Connection, events: &Sender<Event>) -> zbus::Result<()> {
    // a connection of its own would miss nothing either, but this one is there already
    let messages = MessageIterator::from(connection);
    let bus = DBusProxy::new(connection)?;
    bus.add_match_rule("type='signal',interface='org.freedesktop.DBus',member='NameOwnerChanged'".try_into()?)?;
    bus.add_match_rule("type='signal',interface='org.freedesktop.ScreenSaver',member='ActiveChanged'".try_into()?)?;
    for message in messages.flatten() {
        let header = message.header();
        let event = match header.member().map(|m| m.as_str()) {
            Some("NameOwnerChanged") => {
                let (name, _, new): (String, String, String) = message.body().deserialize()?;
                (new.is_empty() && name.starts_with(':')).then_some(Event::Left(name))
            }
            Some("ActiveChanged") if header.interface().is_some_and(|i| i == "org.freedesktop.ScreenSaver") => {
                message.body().deserialize().ok().map(|away| Event::Away { reason: "screen saver", away })
            }
            _ => None,
        };
        if let Some(event) = event
            && events.send(event).is_err()
        {
            break;
        }
    }
    Ok(())
}

/// The login manager's word on locking and sleep. Locking programs that tell nobody need no
/// watching: they cover the wallpaper, and the compositor stops asking for pictures.
fn watch_system(events: &Sender<Event>) -> zbus::Result<()> {
    let connection = Connection::system()?;
    let bus = DBusProxy::new(&connection)?;
    let number = std::env::var("XDG_SESSION_ID").unwrap_or_else(|_| "auto".into());
    let manager = ("org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager");
    let reply = connection.call_method(Some(manager.0), manager.1, Some(manager.2), "GetSession", &(number,))?;
    let path: zbus::zvariant::OwnedObjectPath = reply.body().deserialize()?;
    let messages = MessageIterator::from(&connection);
    let rule = format!(
        "type='signal',sender='org.freedesktop.login1',interface='org.freedesktop.DBus.Properties',path='{}'",
        path.as_str()
    );
    bus.add_match_rule(rule.as_str().try_into()?)?;
    bus.add_match_rule("type='signal',sender='org.freedesktop.login1',member='PrepareForSleep'".try_into()?)?;
    for message in messages.flatten() {
        let header = message.header();
        let event = match header.member().map(|m| m.as_str()) {
            Some("PropertiesChanged") => {
                let body = message.body();
                let (_, changed, _): (String, std::collections::HashMap<String, Value>, Vec<String>) =
                    body.deserialize()?;
                match changed.get("LockedHint") {
                    Some(Value::Bool(away)) => Some(Event::Away { reason: "locked", away: *away }),
                    _ => None,
                }
            }
            Some("PrepareForSleep") => {
                message.body().deserialize().ok().map(|away| Event::Away { reason: "asleep", away })
            }
            _ => None,
        };
        if let Some(event) = event
            && events.send(event).is_err()
        {
            break;
        }
    }
    Ok(())
}
