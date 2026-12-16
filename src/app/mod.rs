//! O app de bandeja (`srv-local.exe`).
//!
//! A thread principal alterna entre dois modos:
//! - **só bandeja**: um laço de mensagens do Win32 mantém o ícone vivo e
//!   atende o menu; nenhuma janela existe (é assim que o app fica no login);
//! - **janela aberta**: `eframe` roda a janela até ela ser fechada, e então
//!   volta para a bandeja. Fechar a janela não encerra o app.
//!
//! Operações e consultas ao Docker rodam em threads do [`backend`].

mod backend;
mod icon;
mod single;
mod snapshot;
mod theme;
mod tray;
mod window;

use std::cell::{Cell, RefCell};
use std::sync::mpsc::Receiver;

use anyhow::Result;
use srv_local::autostart::{self, State};
use srv_local::journal;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, PostThreadMessageW,
    QS_ALLINPUT, TranslateMessage, WM_APP,
};

use backend::{Backend, Job};
use tray::{Command, Tray};

/// O que fazer depois de atender um comando.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Continue,
    Open,
    Quit,
}

/// Tudo que a thread principal compartilha entre a bandeja e a janela.
pub struct Shell {
    backend: Backend,
    /// Ausente no modo snapshot.
    tray: Option<RefCell<Tray>>,
    commands: Receiver<Command>,
    /// "Sair" pedido com a janela aberta.
    quit: Cell<bool>,
}

impl Shell {
    /// Atende os comandos pendentes; devolve os que pedem algo da janela.
    fn drain(&self) -> Vec<Flow> {
        let mut flows = Vec::new();
        while let Ok(cmd) = self.commands.try_recv() {
            let flow = self.handle(cmd);
            if flow != Flow::Continue {
                flows.push(flow);
            }
        }
        flows
    }

    fn handle(&self, cmd: Command) -> Flow {
        match cmd {
            Command::OpenWindow => return Flow::Open,
            Command::Quit => return Flow::Quit,
            Command::Boot => self.backend.submit(Job::Boot),
            Command::Sync => self.backend.submit(Job::Sync),
            Command::OpenFolder => {
                if let Some(root) = self.backend.state().root.clone() {
                    let _ = open::that_detached(root);
                }
            }
            Command::OpenLog => {
                if let Ok(path) = journal::path() {
                    let _ = open::that_detached(path);
                }
            }
            Command::ToggleAutostart => self.toggle_autostart(),
            Command::AppUpdate => {
                let available = self.backend.state().app_update.available().is_some();
                self.backend.submit(if available {
                    Job::InstallAppUpdate
                } else {
                    Job::CheckAppUpdate
                });
            }
        }
        Flow::Continue
    }

    fn toggle_autostart(&self) {
        let result = autostart::app_exe().and_then(|exe| {
            if autostart::state(&exe)? == State::On {
                autostart::disable()?;
                Ok(false)
            } else {
                autostart::enable(&exe)?;
                Ok(true)
            }
        });
        match result {
            Ok(on) => {
                journal::write(if on {
                    "autostart ligado"
                } else {
                    "autostart desligado"
                });
                if let Some(tray) = &self.tray {
                    tray.borrow().set_autostart_checked(on);
                }
            }
            Err(err) => {
                journal::write(&format!("erro no autostart: {err:#}"));
                if let Some(tray) = &self.tray {
                    tray.borrow().set_autostart_checked(autostart_on());
                }
            }
        }
    }

    /// Reflete o estado no ícone e no tooltip da bandeja.
    fn update_tray(&self) {
        let (led, summary, update) = {
            let s = self.backend.state();
            (
                s.led(),
                s.summary(),
                s.app_update.available().map(str::to_owned),
            )
        };
        if let Some(tray) = &self.tray {
            let mut tray = tray.borrow_mut();
            tray.show(led, &summary);
            tray.set_update(update.as_deref());
        }
    }
}

fn autostart_on() -> bool {
    autostart::app_exe()
        .and_then(|exe| autostart::state(&exe))
        .is_ok_and(|s| s == State::On)
}

pub use snapshot::snapshot;

/// Roda o app. Com `background`, começa só na bandeja e faz o boot.
pub fn run(background: bool) -> Result<()> {
    let guard = match single::claim() {
        single::Claim::First(guard) => guard,
        single::Claim::AlreadyRunning => return Ok(()),
    };
    journal::write(&format!(
        "srv-local {} iniciado{}",
        srv_local::VERSION,
        if background { " (login)" } else { "" }
    ));

    // SAFETY: só lê o id da thread atual.
    let main_thread = unsafe { GetCurrentThreadId() };
    let wake = move || {
        // SAFETY: mensagem de thread sem ponteiros; serve só para acordar o laço.
        unsafe { PostThreadMessageW(main_thread, WM_APP, 0, 0) };
    };

    let backend = Backend::start();
    backend.waker.set_tray(wake);
    let (tx, commands) = tray::channel(wake);
    guard.listen({
        let tx = tx.clone();
        move || {
            let _ = tx.send(Command::OpenWindow);
            wake();
        }
    });
    let tray = Tray::new(tx, wake, autostart_on())?;
    let shell = std::rc::Rc::new(Shell {
        backend,
        tray: Some(RefCell::new(tray)),
        commands,
        quit: Cell::new(false),
    });

    if background {
        shell.backend.submit(Job::Boot);
    }
    let mut open = !background;
    loop {
        if open {
            open = false;
            if let Err(err) = window::run(&shell) {
                journal::write(&format!("erro na janela: {err}"));
            }
            // Um "Sair" pedido com a janela aberta chega aqui como Close.
            if shell.drain().contains(&Flow::Quit) || quit_requested(&shell) {
                break;
            }
            continue;
        }
        match pump(&shell) {
            Flow::Open => open = true,
            Flow::Quit => break,
            Flow::Continue => {}
        }
    }
    journal::write("srv-local encerrado");
    let _ = guard;
    Ok(())
}

fn quit_requested(shell: &Shell) -> bool {
    shell.quit.replace(false)
}

/// Espera mensagens do Windows por até 1 s e atende os comandos pendentes.
fn pump(shell: &Shell) -> Flow {
    // SAFETY: espera sem handles; acorda com qualquer mensagem na fila.
    unsafe { MsgWaitForMultipleObjects(0, std::ptr::null(), 0, 1000, QS_ALLINPUT) };
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    // SAFETY: laço de mensagens padrão; `msg` é válido durante as chamadas.
    while unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    shell.update_tray();
    let flows = shell.drain();
    if flows.contains(&Flow::Quit) {
        Flow::Quit
    } else if flows.contains(&Flow::Open) {
        Flow::Open
    } else {
        Flow::Continue
    }
}
