//! Segredos guardados no Gerenciador de Credenciais do Windows, nunca em arquivo.
//!
//! Ficam como credenciais genéricas do usuário (`srv-local/<nome>`), visíveis em
//! Painel de Controle → Gerenciador de Credenciais → Credenciais do Windows.

use anyhow::Result;

/// Token da API da Cloudflare que o usuário cria no painel.
pub const CLOUDFLARE_API_TOKEN: &str = "cloudflare-api-token";
/// Token do túnel, buscado pela API; fica guardado para subir offline.
pub const TUNNEL_TOKEN: &str = "cloudflare-tunnel-token";

fn target(name: &str) -> String {
    format!("srv-local/{name}")
}

#[cfg(windows)]
mod imp {
    use anyhow::{Result, bail};
    use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, GetLastError};
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
        CredReadW, CredWriteW,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn get(target: &str) -> Result<Option<String>> {
        let name = wide(target);
        let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: `name` termina em zero e vive até o fim da chamada; `cred` só é
        // lido se a chamada der certo e é liberado com CredFree.
        unsafe {
            if CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred) == 0 {
                let err = GetLastError();
                if err == ERROR_NOT_FOUND {
                    return Ok(None);
                }
                bail!("CredReadW falhou (erro {err})");
            }
            let blob = std::slice::from_raw_parts(
                (*cred).CredentialBlob,
                (*cred).CredentialBlobSize as usize,
            );
            let value = String::from_utf8(blob.to_vec());
            CredFree(cred.cast());
            Ok(Some(value?))
        }
    }

    pub fn set(target: &str, value: &str) -> Result<()> {
        let mut name = wide(target);
        let mut user = wide("srv-local");
        let mut blob = value.as_bytes().to_vec();
        // SAFETY: todos os ponteiros apontam para buffers locais vivos durante a chamada.
        unsafe {
            let mut cred: CREDENTIALW = std::mem::zeroed();
            cred.Type = CRED_TYPE_GENERIC;
            cred.TargetName = name.as_mut_ptr();
            cred.UserName = user.as_mut_ptr();
            cred.CredentialBlobSize = blob.len() as u32;
            cred.CredentialBlob = blob.as_mut_ptr();
            cred.Persist = CRED_PERSIST_LOCAL_MACHINE;
            if CredWriteW(&cred, 0) == 0 {
                bail!("CredWriteW falhou (erro {})", GetLastError());
            }
        }
        Ok(())
    }

    pub fn delete(target: &str) -> Result<bool> {
        let name = wide(target);
        // SAFETY: `name` termina em zero e vive até o fim da chamada.
        unsafe {
            if CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) == 0 {
                let err = GetLastError();
                if err == ERROR_NOT_FOUND {
                    return Ok(false);
                }
                bail!("CredDeleteW falhou (erro {err})");
            }
        }
        Ok(true)
    }
}

#[cfg(not(windows))]
mod imp {
    use anyhow::{Result, bail};
    pub fn get(_: &str) -> Result<Option<String>> {
        Ok(None)
    }
    pub fn set(_: &str, _: &str) -> Result<()> {
        bail!("segredos só são guardados no Windows")
    }
    pub fn delete(_: &str) -> Result<bool> {
        Ok(false)
    }
}

/// Lê um segredo; `None` se não existir.
pub fn get(name: &str) -> Result<Option<String>> {
    imp::get(&target(name))
}

pub fn set(name: &str, value: &str) -> Result<()> {
    imp::set(&target(name), value)
}

/// Apaga; `false` se não existia.
pub fn delete(name: &str) -> Result<bool> {
    imp::delete(&target(name))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn grava_le_e_apaga() {
        let name = format!("teste-{}", std::process::id());
        assert_eq!(get(&name).unwrap(), None);
        set(&name, "valor ✓").unwrap();
        assert_eq!(get(&name).unwrap().as_deref(), Some("valor ✓"));
        assert!(delete(&name).unwrap());
        assert!(!delete(&name).unwrap());
    }
}
