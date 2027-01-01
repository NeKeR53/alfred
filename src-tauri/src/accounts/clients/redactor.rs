//! Masquage des secrets dans un contenu lu en flux.

use crate::accounts::api::{written_forms, MASK};

/// Retire les secrets d’un contenu brut lu morceau par morceau : un secret à cheval sur deux morceaux est reconnu,
/// car les derniers octets de chaque morceau sont gardés jusqu’au suivant.
pub struct Redactor {
    forms: Vec<Vec<u8>>,
    starts: [bool; 256],
    longest: usize,
    carry: Vec<u8>,
}

impl Redactor {
    pub fn new(secrets: &[String]) -> Self {
        let mut forms: Vec<Vec<u8>> = secrets
            .iter()
            .filter(|secret| secret.len() >= 4)
            .flat_map(|secret| written_forms(secret))
            .filter(|form| !form.is_empty())
            .map(String::into_bytes)
            .collect();
        forms.sort_by_key(|form| std::cmp::Reverse(form.len()));
        forms.dedup();
        let mut starts = [false; 256];
        for form in &forms {
            starts[form[0] as usize] = true;
        }
        let longest = forms.first().map_or(0, Vec::len);
        Self { forms, starts, longest, carry: Vec::new() }
    }

    fn scan(&mut self, input: &[u8], last: bool) -> Vec<u8> {
        if self.forms.is_empty() {
            return input.to_vec();
        }
        let mut buffer = std::mem::take(&mut self.carry);
        buffer.extend_from_slice(input);
        let mut out = Vec::with_capacity(buffer.len());
        // Au-delà de `safe`, un secret pourrait continuer dans le morceau suivant.
        let safe = if last { buffer.len() } else { buffer.len().saturating_sub(self.longest - 1) };
        let mut index = 0;
        while index < safe {
            // Les octets qui ne peuvent pas commencer un secret sont recopiés d’un bloc.
            let run = buffer[index..safe].iter().position(|byte| self.starts[*byte as usize]).unwrap_or(safe - index);
            out.extend_from_slice(&buffer[index..index + run]);
            index += run;
            if index >= safe {
                break;
            }
            match self.forms.iter().find(|form| buffer[index..].starts_with(form)) {
                Some(form) => {
                    out.extend_from_slice(MASK.as_bytes());
                    index += form.len();
                }
                None => {
                    out.push(buffer[index]);
                    index += 1;
                }
            }
        }
        // Peut-être le début d’un secret : il attend le morceau suivant.
        self.carry = buffer[index.min(buffer.len())..].to_vec();
        out
    }

    /// Morceau suivant : rend ce qui est sûr, garde la fin pour le morceau d’après.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<u8> {
        self.scan(chunk, false)
    }

    /// Fin du contenu : rend ce qui restait.
    pub fn finish(&mut self) -> Vec<u8> {
        self.scan(&[], true)
    }

    /// Tout un contenu d’un coup.
    pub fn all(secrets: &[String], bytes: &[u8]) -> Vec<u8> {
        let mut redactor = Self::new(secrets);
        let mut out = redactor.push(bytes);
        out.extend(redactor.finish());
        out
    }
}
