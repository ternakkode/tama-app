use std::sync::mpsc::Receiver;

use ksni::blocking::{Handle, TrayMethods as _};
use ksni::menu::{CheckmarkItem, MenuItem, StandardItem};
use tokio::sync::mpsc::UnboundedSender;

use super::Change;
use crate::icon::icon;
use crate::menu::{Menu, Row, Wish};
use crate::message;

struct Tray {
    icon: ksni::Icon,
    menu: Menu,
    has_filler: bool,
    pressed: UnboundedSender<Wish>,
}

pub fn missing() -> Option<&'static str> {
    let has_tray = || -> zbus::Result<bool> {
        let desktop = zbus::blocking::Connection::session()?;
        let names = zbus::blocking::fdo::DBusProxy::new(&desktop)?;
        Ok(names.name_has_owner("org.kde.StatusNotifierWatcher".try_into()?)?)
    };
    (!has_tray().unwrap_or(false)).then_some(
        "This desktop does not show the Terbot icon. On GNOME, install the AppIndicator extension.",
    )
}

pub async fn desktop_ended() {
    match zbus::Connection::session().await {
        Ok(desktop) => desktop.closed().await,
        Err(error) => tracing::warn!(%error, "this session has no desktop"),
    }
}

pub fn run(changes: Receiver<Change>, pressed: UnboundedSender<Wish>) -> anyhow::Result<()> {
    let mut shown: Option<Handle<Tray>> = None;
    for change in changes {
        match (change, &shown) {
            (Change::Message(text), _) => message::show(&text),
            (Change::Menu(menu), Some(tray)) => {
                tray.update(|tray| tray.show(menu));
            }
            (Change::Menu(menu), None) => {
                let tray = Tray::new(menu, pressed.clone());
                shown = Some(tray.assume_sni_available(true).spawn()?);
            }
        }
    }
    if let Some(tray) = shown {
        tray.shutdown().wait();
    }
    Ok(())
}

impl Tray {
    fn new(menu: Menu, pressed: UnboundedSender<Wish>) -> Self {
        let icon = icon();
        let argb = icon.rgba.as_chunks::<4>().0;
        Self {
            icon: ksni::Icon {
                width: icon.pixels as i32,
                height: icon.pixels as i32,
                data: argb
                    .iter()
                    .flat_map(|[red, green, blue, alpha]| [*alpha, *red, *green, *blue])
                    .collect(),
            },
            menu,
            has_filler: false,
            pressed,
        }
    }

    fn show(&mut self, menu: Menu) {
        if self.menu != menu {
            self.menu = menu;
            self.has_filler = !self.has_filler;
        }
    }
}

impl ksni::Tray for Tray {
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "terbot".to_owned()
    }

    fn title(&self) -> String {
        "Terbot".to_owned()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![self.icon.clone()]
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut items = Vec::new();
        for group in &self.menu {
            if !items.is_empty() {
                items.push(MenuItem::Separator);
            }
            items.extend(group.iter().map(item));
        }
        if self.has_filler {
            items.push(
                StandardItem {
                    visible: false,
                    ..Default::default()
                }
                .into(),
            );
        }
        items
    }
}

fn item(row: &Row) -> MenuItem<Tray> {
    let (label, wish) = (row.text.clone(), row.wish);
    let activate = Box::new(move |tray: &mut Tray| {
        let _ = tray.pressed.send(wish);
    });
    match row.checked {
        Some(checked) => CheckmarkItem {
            label,
            checked,
            activate,
            ..Default::default()
        }
        .into(),
        None => StandardItem {
            label,
            activate,
            ..Default::default()
        }
        .into(),
    }
}
