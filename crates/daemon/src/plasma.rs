//! Plasma's side of the bus: choose its wallpaper, and give it back.
//!
//! Plasma keeps a wallpaper's settings for each kind of wallpaper apart. So the way back is only
//! the old kind's name; what the user had set for it is still there, untouched.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};

use deskreel_core::monitor::Monitor;
use deskreel_core::wallpaper::Wallpaper;
use deskreel_core::{files, names};
use serde::Deserialize;
use zbus::blocking::Connection;
use zbus::zvariant::Value;

use crate::events::Answer;

const SERVICE: &str = "org.kde.plasmashell";
const SHELL: (&str, &str) = ("/PlasmaShell", "org.kde.PlasmaShell");

/// Plasma's ordinary picture wallpaper, for when nothing better is known.
const PICTURE: &str = "org.kde.image";

pub struct Plasma {
    /// Its own connection: while Plasma is asked something it may ask the service in turn.
    connection: Connection,
}

/// A desktop as Plasma's scripting describes it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Desktop {
    /// Plasma's own number for it. It stays when monitors are swapped or reordered.
    id: u32,
    /// Where it is now; -1 for one whose monitor is not connected.
    screen: i32,
    x: i32,
    y: i32,
    plugin: String,
    /// What the ordinary picture wallpaper is set to here.
    picture: String,
}

const LIST: &str = r#"
const list = [];
for (const desktop of desktops()) {
    const place = desktop.screen < 0 ? {x: 0, y: 0} : screenGeometry(desktop.screen);
    desktop.currentConfigGroup = ["Wallpaper", "org.kde.image", "General"];
    list.push({id: desktop.id, screen: desktop.screen, x: place.x, y: place.y, plugin: desktop.wallpaperPlugin,
               picture: String(desktop.readConfig("Image", ""))});
}
print(JSON.stringify(list));
"#;

/// Gives desktops their old kind of wallpaper back: `OLD` is put in as {number: kind}.
const GIVE_BACK: &str = r#"
const old = OLD;
for (const desktop of desktops()) {
    if (desktop.id in old) desktop.wallpaperPlugin = old[desktop.id];
}
"#;

/// Is this session Plasma's? The variable is set by every desktop for exactly this question.
pub fn is_here() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|names| names.split(':').any(|name| name == "KDE"))
}

impl Plasma {
    pub fn connect() -> Answer<Self> {
        let connection = Connection::session().map_err(|e| format!("Plasma cannot be reached: {e}."))?;
        Ok(Plasma { connection })
    }

    fn call<B>(&self, member: &str, body: &B) -> Answer<zbus::Message>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        self.connection.call_method(Some(SERVICE), SHELL.0, Some(SHELL.1), member, body).map_err(|e| {
            tracing::warn!("Plasma, {member}: {e}");
            "Plasma's desktop does not answer. Is it running?".to_owned()
        })
    }

    pub fn desktops(&self) -> Answer<Vec<Desktop>> {
        let text: String = self
            .call("evaluateScript", &(LIST,))?
            .body()
            .deserialize()
            .map_err(|e| format!("Plasma gave an answer that DeskReel does not understand: {e}."))?;
        serde_json::from_str(text.trim()).map_err(|e| {
            tracing::warn!("Plasma's desktops: {e}: {text}");
            "Plasma did not say which desktops there are. Its scripting may be switched off on this computer.".into()
        })
    }

    /// Make DeskReel the wallpaper of these monitors. What was there before is written down first.
    pub fn choose(&self, wanted: &[(Monitor, Wallpaper)]) -> Answer<()> {
        let desktops = self.desktops()?;
        let mut before = Before::load();
        for (monitor, wallpaper) in wanted {
            let Some(desktop) = desktop_of(monitor, &desktops) else {
                return Err(format!("Plasma has no desktop on the monitor {}.", monitor.name));
            };
            if desktop.plugin != names::APP_ID {
                before.0.insert(desktop.id, desktop.plugin.clone());
            }
            before
                .save()
                .map_err(|e| format!("The old wallpaper could not be written down, so nothing was changed: {e}."))?;
            let values = HashMap::from([
                ("File", Value::from(wallpaper.file.to_string_lossy().into_owned())),
                ("Fit", Value::from(wallpaper.fit.to_string())),
                ("Behind", Value::from(behind(desktop).to_string_lossy().into_owned())),
            ]);
            self.call("setWallpaper", &(names::APP_ID, values, desktop.screen as u32))?;
        }
        Ok(())
    }

    /// Give every desktop the wallpaper it had before DeskReel, also those whose monitor is not
    /// connected, or only the one on `monitor`.
    pub fn give_back(&self, monitor: Option<&Monitor>) -> Answer<()> {
        let mut before = Before::load();
        let desktops = self.desktops()?;
        let one = monitor.map(|m| desktop_of(m, &desktops).map(|d| d.id));
        let ours = desktops.iter().filter(|d| d.plugin == names::APP_ID && one.is_none_or(|id| id == Some(d.id)));
        let old: BTreeMap<u32, String> =
            ours.map(|d| (d.id, before.0.remove(&d.id).unwrap_or_else(|| PICTURE.into()))).collect();
        if !old.is_empty() {
            let old = serde_json::to_string(&old).map_err(|e| e.to_string())?;
            self.call("evaluateScript", &(GIVE_BACK.replace("OLD", &old),))?;
        }
        if one.is_none() {
            before.0.clear();
        }
        before.save().map_err(|e| format!("The list of old wallpapers could not be written: {e}."))
    }

    /// The picture that was on a monitor before DeskReel.
    pub fn picture_behind(&self, monitor: &Monitor) -> Answer<PathBuf> {
        let desktops = self.desktops()?;
        Ok(desktop_of(monitor, &desktops).map(behind).unwrap_or_default())
    }

    /// Whether any monitor still has DeskReel as its wallpaper.
    pub fn in_use(&self) -> bool {
        self.desktops().is_ok_and(|list| list.iter().any(|d| d.plugin == names::APP_ID))
    }
}

/// Plasma numbers its screens and does not say their names; their places tell which is which.
/// With fractional scaling the two sides round differently, so near enough has to do.
fn desktop_of<'a>(monitor: &Monitor, desktops: &'a [Desktop]) -> Option<&'a Desktop> {
    desktops.iter().find(|d| d.screen >= 0 && (d.x - monitor.x).abs() <= 2 && (d.y - monitor.y).abs() <= 2)
}

fn behind(desktop: &Desktop) -> PathBuf {
    let set = PathBuf::from(decoded(desktop.picture.strip_prefix("file://").unwrap_or(&desktop.picture)));
    let default = || Path::new("/usr/share/wallpapers/Next").to_owned();
    let chosen = if set.is_absolute() && set.exists() { set } else { default() };
    if chosen.is_dir() { largest_picture(&chosen.join("contents/images")).unwrap_or_default() } else { chosen }
}

/// Plasma's own wallpapers are folders with one picture for each size, named like "1920x1080.png".
fn largest_picture(folder: &Path) -> Option<PathBuf> {
    let size = |path: &PathBuf| {
        let (w, h) = path.file_stem()?.to_str()?.split_once('x')?;
        Some(w.parse::<u64>().ok()? * h.parse::<u64>().ok()?)
    };
    std::fs::read_dir(folder).ok()?.flatten().map(|e| e.path()).max_by_key(|path| size(path).unwrap_or(0))
}

/// "%20" and the like, as addresses have them.
fn decoded(address: &str) -> String {
    let bytes = address.as_bytes();
    let mut text = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'%').then(|| address.get(at + 1..at + 3)).flatten();
        if let Some(byte) = code.and_then(|c| u8::from_str_radix(c, 16).ok()) {
            text.push(byte);
            at += 3;
        } else {
            text.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(text).unwrap_or_else(|_| address.to_owned())
}

/// Which kind of wallpaper each desktop had, by Plasma's number for it.
#[derive(Debug, Default, PartialEq)]
struct Before(BTreeMap<u32, String>);

impl Before {
    fn load() -> Self {
        let text = std::fs::read_to_string(files::plasma_before_file()).unwrap_or_default();
        Before(serde_json::from_str(&text).unwrap_or_default())
    }

    fn save(&self) -> io::Result<()> {
        let file = files::plasma_before_file();
        if self.0.is_empty() {
            return match std::fs::remove_file(&file) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        files::write_whole(&file, &serde_json::to_vec(&self.0).map_err(io::Error::other)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desktop(screen: i32, x: i32, picture: &str) -> Desktop {
        Desktop { id: 7, screen, x, y: 0, plugin: PICTURE.into(), picture: picture.into() }
    }

    #[test]
    fn monitors_are_matched_by_their_place() {
        let list = [desktop(0, 1920, ""), desktop(1, 0, "")];
        let monitor = |x| Monitor { x, ..Default::default() };
        assert_eq!(desktop_of(&monitor(0), &list).unwrap().screen, 1);
        assert_eq!(desktop_of(&monitor(1921), &list).unwrap().screen, 0);
        assert!(desktop_of(&monitor(800), &list).is_none());
        assert!(desktop_of(&monitor(0), &[desktop(-1, 0, "")]).is_none(), "its monitor is not connected");
    }

    #[test]
    fn the_old_picture_is_found_in_every_way_plasma_writes_it() {
        let folder = std::env::temp_dir().join(format!("deskreel-behind-{}", std::process::id()));
        let images = folder.join("A wall/contents/images");
        std::fs::create_dir_all(&images).unwrap();
        for name in ["1280x720.png", "3840x2160.png", "1920x1080.png"] {
            std::fs::write(images.join(name), "").unwrap();
        }
        let one = images.join("1280x720.png");
        let address = format!("file://{}", one.display()).replace(' ', "%20");
        assert_eq!(behind(&desktop(0, 0, &address)), one);
        assert_eq!(behind(&desktop(0, 0, &one.display().to_string())), one);
        let whole = folder.join("A wall/").display().to_string();
        assert_eq!(behind(&desktop(0, 0, &whole)), images.join("3840x2160.png"));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn addresses_are_decoded_and_strange_ones_left_alone() {
        assert_eq!(decoded("/a%20b%C3%A9"), "/a bé");
        assert_eq!(decoded("/100%"), "/100%");
        assert_eq!(decoded("/%zz"), "/%zz");
    }
}
