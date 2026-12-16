//! Ícone e menu da bandeja.
//!
//! Os eventos do tray-icon chegam por handlers globais (em qualquer thread);
//! aqui eles viram [`Command`]s num canal e acordam a thread principal.

use std::sync::mpsc::{Receiver, Sender};

use anyhow::Result;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use super::icon::{self, Led};

const UPDATE_IDLE: &str = "Procurar atualização";

/// O que o usuário pediu pela bandeja (ou por outra cópia do app).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    OpenWindow,
    Boot,
    Sync,
    OpenFolder,
    OpenLog,
    ToggleAutostart,
    /// Procura versão nova, ou instala a que já achou.
    AppUpdate,
    Quit,
}

struct Ids {
    open: MenuId,
    boot: MenuId,
    sync: MenuId,
    folder: MenuId,
    log: MenuId,
    autostart: MenuId,
    update: MenuId,
    quit: MenuId,
}

pub struct Tray {
    icon: TrayIcon,
    autostart: CheckMenuItem,
    update: MenuItem,
    update_label: String,
    led: Option<Led>,
    tooltip: String,
}

/// Cria o canal de comandos e liga os handlers do tray-icon a ele.
/// `wake` é chamado depois de cada comando, para acordar a thread principal.
pub fn channel(
    wake: impl Fn() + Send + Sync + Clone + 'static,
) -> (Sender<Command>, Receiver<Command>) {
    let (tx, rx) = std::sync::mpsc::channel();
    {
        let tx = tx.clone();
        let wake = wake.clone();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = tx.send(Command::OpenWindow);
                wake();
            }
        }));
    }
    (tx, rx)
}

impl Tray {
    pub fn new(
        tx: Sender<Command>,
        wake: impl Fn() + Send + Sync + 'static,
        autostart_on: bool,
    ) -> Result<Self> {
        let open = MenuItem::new("Abrir painel", true, None);
        let boot = MenuItem::new("Subir instâncias ligadas", true, None);
        let sync = MenuItem::new("Sincronizar gateway", true, None);
        let folder = MenuItem::new("Abrir pasta das instâncias", true, None);
        let log = MenuItem::new("Abrir log", true, None);
        let autostart = CheckMenuItem::new("Subir com o Windows", true, autostart_on, None);
        let update = MenuItem::new(UPDATE_IDLE, true, None);
        let quit = MenuItem::new("Sair (containers continuam)", true, None);

        let menu = Menu::new();
        menu.append_items(&[
            &open,
            &PredefinedMenuItem::separator(),
            &boot,
            &sync,
            &PredefinedMenuItem::separator(),
            &folder,
            &log,
            &autostart,
            &update,
            &PredefinedMenuItem::separator(),
            &quit,
        ])?;

        let ids = Ids {
            open: open.id().clone(),
            boot: boot.id().clone(),
            sync: sync.id().clone(),
            folder: folder.id().clone(),
            log: log.id().clone(),
            autostart: autostart.id().clone(),
            update: update.id().clone(),
            quit: quit.id().clone(),
        };
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
            let id = event.id();
            let cmd = if *id == ids.open {
                Command::OpenWindow
            } else if *id == ids.boot {
                Command::Boot
            } else if *id == ids.sync {
                Command::Sync
            } else if *id == ids.folder {
                Command::OpenFolder
            } else if *id == ids.log {
                Command::OpenLog
            } else if *id == ids.autostart {
                Command::ToggleAutostart
            } else if *id == ids.update {
                Command::AppUpdate
            } else if *id == ids.quit {
                Command::Quit
            } else {
                return;
            };
            let _ = tx.send(cmd);
            wake();
        })));

        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("srv-local")
            .with_icon(tray_icon(Led::Off)?)
            .build()?;
        Ok(Self {
            icon,
            autostart,
            update,
            update_label: UPDATE_IDLE.into(),
            led: Some(Led::Off),
            tooltip: "srv-local".into(),
        })
    }

    /// Atualiza LED e tooltip, só se mudaram.
    pub fn show(&mut self, led: Led, tooltip: &str) {
        if self.led != Some(led)
            && let Ok(icon) = tray_icon(led)
        {
            let _ = self.icon.set_icon(Some(icon));
            self.led = Some(led);
        }
        if self.tooltip != tooltip {
            let _ = self.icon.set_tooltip(Some(tooltip));
            self.tooltip = tooltip.to_owned();
        }
    }

    pub fn set_autostart_checked(&self, on: bool) {
        self.autostart.set_checked(on);
    }

    /// Mostra no menu a versão nova, se houver.
    pub fn set_update(&mut self, available: Option<&str>) {
        let label = match available {
            Some(version) => format!("Atualizar para {version}"),
            None => UPDATE_IDLE.to_owned(),
        };
        if self.update_label != label {
            self.update.set_text(&label);
            self.update_label = label;
        }
    }
}

fn tray_icon(led: Led) -> Result<Icon> {
    const SIZE: u32 = 32;
    Ok(Icon::from_rgba(icon::render(led, SIZE), SIZE, SIZE)?)
}
