use std::sync::Arc;
use std::sync::mpsc::Receiver;

use tokio::sync::mpsc::UnboundedSender;
use tray_icon::menu::{
    CheckMenuItem, IsMenuItem, Menu as NativeMenu, MenuEvent, MenuId, MenuItem, MenuItemKind,
    PredefinedMenuItem,
};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::WindowId;

use super::Change;
use crate::icon::icon;
use crate::menu::{Menu, Row, Wish};
use crate::message;

enum Happened {
    Change(Change),
    Press(MenuId),
    NoMoreChanges,
}

struct Screen {
    tray: Option<Tray>,
    pressed: UnboundedSender<Wish>,
    ended: anyhow::Result<()>,
}

struct Tray {
    _icon: TrayIcon,
    menu: NativeMenu,
    rows: Vec<Shown>,
}

struct Shown {
    place: usize,
    row: Row,
    item: Box<dyn IsMenuItem>,
}

pub fn missing() -> Option<&'static str> {
    None
}

pub async fn desktop_ended() {
    std::future::pending().await
}

pub fn run(changes: Receiver<Change>, pressed: UnboundedSender<Wish>) -> anyhow::Result<()> {
    let mut events = EventLoop::with_user_event();
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS as _};
        events
            .with_activation_policy(ActivationPolicy::Accessory)
            .with_default_menu(false);
    }
    let events = events.build()?;
    let proxy = events.create_proxy();
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        let _ = proxy.send_event(Happened::Press(event.id));
    })));
    let proxy = events.create_proxy();
    std::thread::spawn(move || {
        for change in changes {
            if proxy.send_event(Happened::Change(change)).is_err() {
                return;
            }
        }
        let _ = proxy.send_event(Happened::NoMoreChanges);
    });
    let mut screen = Screen {
        tray: None,
        pressed,
        ended: Ok(()),
    };
    events.run_app(&mut screen)?;
    screen.ended
}

impl ApplicationHandler<Happened> for Screen {
    fn resumed(&mut self, _: &ActiveEventLoop) {}

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}

    fn user_event(&mut self, event_loop: &ActiveEventLoop, happened: Happened) {
        match happened {
            Happened::Change(change) => self.ended = self.take(change),
            Happened::Press(id) => self.press(&id),
            Happened::NoMoreChanges => event_loop.exit(),
        }
        if self.ended.is_err() {
            event_loop.exit();
        }
    }
}

impl Screen {
    fn take(&mut self, change: Change) -> anyhow::Result<()> {
        match (change, &mut self.tray) {
            (Change::Message(text), _) => message::show(&text),
            (Change::Menu(menu), Some(tray)) => tray.show(menu)?,
            (Change::Menu(menu), None) => self.tray = Some(Tray::new(menu)?),
        }
        Ok(())
    }

    fn press(&self, id: &MenuId) {
        let mut rows = self.tray.iter().flat_map(|tray| &tray.rows);
        if let Some(shown) = rows.find(|shown| shown.item.id() == id) {
            let _ = self.pressed.send(shown.row.wish);
        }
    }
}

impl Tray {
    fn new(menu: Menu) -> anyhow::Result<Self> {
        let native = NativeMenu::new();
        let mut rows = Vec::new();
        let mut place = 0;
        for group in menu {
            if place > 0 {
                native.append(&PredefinedMenuItem::separator())?;
                place += 1;
            }
            for row in group {
                let shown = Shown::new(place, row);
                native.append(shown.item.as_ref())?;
                rows.push(shown);
                place += 1;
            }
        }
        let icon = icon();
        let icon = Icon::from_rgba(icon.rgba, icon.pixels, icon.pixels)?;
        let tray = TrayIconBuilder::new()
            .with_id("tama")
            .with_tooltip("Tama")
            .with_menu(Box::new(native.clone()));
        #[cfg(target_os = "macos")]
        let tray = tray.with_icon_templated(icon);
        #[cfg(not(target_os = "macos"))]
        let tray = tray.with_icon(icon);
        Ok(Self {
            _icon: tray.build()?,
            menu: native,
            rows,
        })
    }

    fn show(&mut self, menu: Menu) -> anyhow::Result<()> {
        for (shown, row) in self.rows.iter_mut().zip(menu.into_iter().flatten()) {
            if shown.row != row {
                self.menu.remove_at(shown.place);
                *shown = Shown::new(shown.place, row);
                self.menu.insert(shown.item.as_ref(), shown.place)?;
            } else if let MenuItemKind::Check(item) = shown.item.kind() {
                item.set_checked(row.checked == Some(true));
            }
        }
        Ok(())
    }
}

impl Shown {
    fn new(place: usize, row: Row) -> Self {
        let item: Box<dyn IsMenuItem> = match row.checked {
            Some(checked) => Box::new(CheckMenuItem::new(&row.text, true, checked, None)),
            None => Box::new(MenuItem::new(&row.text, true, None)),
        };
        Self { place, row, item }
    }
}
