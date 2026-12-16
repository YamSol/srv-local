//! Uma cópia só do app por sessão do Windows.
//!
//! A primeira cópia cria um mutex com nome e um evento. Uma segunda cópia
//! (por exemplo, abrir o atalho com o app já na bandeja) só dispara o evento,
//! e a primeira abre a janela.

use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent,
    WaitForSingleObject,
};

const MUTEX: &str = "Local\\srv-local.single";
const SHOW_EVENT: &str = "Local\\srv-local.show";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Mantém o mutex vivo enquanto o app roda.
pub struct Guard {
    _mutex: HANDLE,
    event: HANDLE,
}

// Handles do kernel podem ser usados de qualquer thread.
unsafe impl Send for Guard {}
unsafe impl Sync for Guard {}

pub enum Claim {
    /// Somos a primeira cópia.
    First(Guard),
    /// Já havia outra; ela foi avisada para abrir a janela.
    AlreadyRunning,
}

pub fn claim() -> Claim {
    let name = wide(MUTEX);
    // SAFETY: nome terminado em zero; o handle vive até o fim do processo.
    let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    // SAFETY: lê o erro da chamada acima, na mesma thread.
    let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if existed {
        signal_show();
        return Claim::AlreadyRunning;
    }
    let event_name = wide(SHOW_EVENT);
    // SAFETY: evento com reset automático, nome terminado em zero.
    let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, event_name.as_ptr()) };
    Claim::First(Guard {
        _mutex: mutex,
        event,
    })
}

fn signal_show() {
    let name = wide(SHOW_EVENT);
    // SAFETY: abre o evento da primeira cópia só para sinalizar.
    unsafe {
        let event = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
        if !event.is_null() {
            SetEvent(event);
        }
    }
}

impl Guard {
    /// Chama `on_show` (numa thread própria) toda vez que outra cópia pedir a janela.
    pub fn listen(&self, on_show: impl Fn() + Send + 'static) {
        if self.event.is_null() {
            return;
        }
        let event = self.event as usize;
        std::thread::Builder::new()
            .name("single-instance".into())
            .spawn(move || {
                loop {
                    // SAFETY: o handle vive enquanto o processo (e o Guard) viver.
                    let r = unsafe { WaitForSingleObject(event as HANDLE, INFINITE) };
                    if r != 0 {
                        break;
                    }
                    on_show();
                }
            })
            .expect("thread do single-instance");
    }
}
