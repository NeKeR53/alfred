//! Trousseau du système (Trousseau d’accès de macOS, Gestionnaire d’identification de Windows).

/// Pourquoi le trousseau n’a pas répondu. Les données attachées par la bibliothèque sont laissées là : elles peuvent
/// porter les octets du secret. La cause donnée par le système (en anglais) va au journal technique.
pub(in crate::accounts) enum KeychainError {
    NoAccess,
    Platform,
    Unreadable,
    TooLong(u32),
    Ambiguous,
    Other,
}

fn known(error: keyring::Error) -> KeychainError {
    if let keyring::Error::NoStorageAccess(cause) | keyring::Error::PlatformFailure(cause) = &error {
        log::warn!("trousseau : {cause}");
    }
    match error {
        keyring::Error::NoStorageAccess(_) => KeychainError::NoAccess,
        keyring::Error::PlatformFailure(_) => KeychainError::Platform,
        keyring::Error::BadEncoding(_) => KeychainError::Unreadable,
        keyring::Error::TooLong(_, limit) => KeychainError::TooLong(limit),
        keyring::Error::Ambiguous(_) => KeychainError::Ambiguous,
        _ => KeychainError::Other,
    }
}

pub(in crate::accounts) fn get(service: &str, account: &str) -> Result<Option<String>, KeychainError> {
    match keyring::Entry::new(service, account).and_then(|entry| entry.get_password()) {
        Ok(value) => Ok(Some(value)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(known(error)),
    }
}

pub(in crate::accounts) fn set(service: &str, account: &str, value: &str) -> Result<(), KeychainError> {
    keyring::Entry::new(service, account).and_then(|entry| entry.set_password(value)).map_err(known)
}

/// Une entrée déjà absente n’est pas une erreur.
pub(in crate::accounts) fn delete(service: &str, account: &str) -> Result<(), KeychainError> {
    match keyring::Entry::new(service, account).and_then(|entry| entry.delete_credential()) {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(known(error)),
    }
}
