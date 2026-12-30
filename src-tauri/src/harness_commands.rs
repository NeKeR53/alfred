//! Commandes d’un agent, telles que son harnais les montre, et ce qu’Alfred accepte sans demander : la CLI `alfred`, et
//! les scripts et les commandes des skills permis, lancés seuls (AP-59, AP-67).
//!
//! Codex envoie la commande enveloppée dans son shell : `/bin/zsh -lc '…'` sur un Mac, `'C:\…\powershell.exe' -Command
//! '…'` sous Windows. Sans défaire cette enveloppe, Alfred ne reconnaissait sous Windows ni `alfred memory_search`, ni
//! le script d’un skill autorisé : en « Écrire dans son dossier », il les refusait sans le dire.
//!
//! Une commande ne passe que si elle est comprise en entier. Un enchaînement, une redirection, une substitution ou un
//! interpréteur rangé ailleurs que chez le système ne passent jamais.

#[cfg(test)]
pub(crate) use crate::agents::api::shell::commands_of;
pub use crate::agents::api::shell::{is_granted_command, names_a_program, program_name, unwrapped, Granted, Shell};

/// La commande est la CLI `alfred` seule : le cœur vérifie lui-même chacun de ses appels.
pub fn is_alfred_command(command: &str, shell: Shell) -> bool {
    match unwrapped(command, shell) {
        (Shell::Posix, script) => is_alfred_line(&script) || is_alfred_line(command),
        (Shell::PowerShell, script) => is_alfred_powershell(&script),
    }
}

/// Une commande shell qui ne fait que lancer `alfred` (un seul programme, sans enchaînement ni substitution) : les
/// harnais la laissent passer sans demander.
pub fn is_alfred_line(command: &str) -> bool {
    let command = command.trim();
    let command = command.strip_prefix("bash -lc ").or_else(|| command.strip_prefix("/bin/zsh -lc ")).unwrap_or(command);
    let command = command.trim_matches(|c| c == '\'' || c == '"').trim();
    let Some(rest) = command.strip_prefix("alfred") else { return false };
    if !(rest.is_empty() || rest.starts_with(' ')) {
        return false;
    }
    let safe = |head: &str| !["&&", "||", ";", "|", "`", "$(", ">", "<", "&", "\n"].iter().any(|danger| head.contains(danger));
    // Un document en ligne (`<<'EOF'`) donne du code à `alfred run` : il est permis s’il finit la commande.
    let Some((head, document)) = rest.split_once("<<") else { return safe(rest) };
    let Some((tag, body)) = document.split_once('\n') else { return false };
    let tag = tag.trim().trim_start_matches('-').trim_matches(|c| c == '\'' || c == '"');
    let quoted = document.trim_start().starts_with(['\'', '"']);
    // Sans guillemets, le shell remplacerait `$(…)` dans le document : seul un document cité est permis.
    quoted && !tag.is_empty() && body.trim_end().lines().last().map(str::trim) == Some(tag) && safe(head)
}

/// Comme `is_alfred_line`, pour PowerShell : en plus, ni sous-expression (`(…)`, `@(…)`), ni bloc, ni variable, qui
/// y exécutent ou lisent autre chose, même entre guillemets doubles. `--json "@fichier"` passe : cité, `@` est un texte.
pub fn is_alfred_powershell(command: &str) -> bool {
    !command.contains("<<") && !command.contains(['(', ')', '{', '}', '$', '\n', '\r']) && at_signs_are_quoted(command) && is_alfred_line(command)
}

/// Chaque `@` est entre guillemets fermés. Nu, PowerShell y lit une variable étalée (`@args`), un tableau ou un document en
/// ligne (`@"`). Il prend aussi les guillemets courbes pour des guillemets : une apostrophe de texte ferme `'…'`.
fn at_signs_are_quoted(command: &str) -> bool {
    let quote = |c: char| match c {
        '"' | '“' | '”' | '„' => Some('"'),
        '\'' | '‘' | '’' | '‚' | '‛' => Some('\''),
        _ => None,
    };
    let mut open = None;
    for c in command.chars() {
        match (open, quote(c)) {
            (None, Some(kind)) => open = Some(kind),
            (Some(kind), Some(found)) if kind == found => open = None,
            (None, None) if c == '@' => return false,
            _ => {}
        }
    }
    open.is_none() || !command.contains('@')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sous Windows aussi, `alfred memory_search` passe : la mémoire est ouverte aux agents.
    #[test]
    fn the_alfred_command_is_known_in_every_shell() {
        let power = |script: &str| format!(r"'C:\Program Files\PowerShell\7\pwsh.exe' -Command '{script}'");
        assert!(is_alfred_command(&power("alfred memory_search \"budget 2027\""), Shell::Posix));
        assert!(is_alfred_command(&power("[Console]::OutputEncoding=[System.Text.Encoding]::UTF8;\nalfred memory_read"), Shell::Posix));
        assert!(!is_alfred_command(&power("alfred memory_read; Remove-Item x"), Shell::Posix));
        assert!(!is_alfred_command(&power("alfred call a/b $env:SECRET"), Shell::Posix));
        assert!(is_alfred_command("/bin/zsh -lc 'alfred memory_search \"budget\"'", Shell::Posix));
        // `--json "@fichier"`, la forme des guides, telle que Codex et Claude Code l’envoient dans chaque shell.
        let file = "alfred create_automation --json \"@.alfred/tmp/colis.json\"";
        assert!(is_alfred_command(&power(file), Shell::Posix));
        assert!(is_alfred_command(&power(&format!("[Console]::OutputEncoding=[System.Text.Encoding]::UTF8;\n{file}")), Shell::Posix));
        assert!(is_alfred_command(r#"'C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe' -Command "alfred create_automation --json '@.alfred/tmp/colis.json'""#, Shell::Posix));
        assert!(!is_alfred_command(&power("alfred create_automation --json @args"), Shell::Posix));
        for shell in [Shell::Posix, Shell::PowerShell] {
            assert!(is_alfred_command(file, shell), "{shell:?}");
        }
        for wrapped in ["/bin/zsh -lc", "bash -lc", "sh -c"] {
            assert!(is_alfred_command(&format!("{wrapped} '{file}'"), Shell::Posix), "{wrapped}");
        }
        assert!(is_alfred_command("alfred memory_read", Shell::PowerShell));
        assert!(is_alfred_command("bash -lc \"alfred run - <<'EOF'\nconst x = 1;\nEOF\"", Shell::Posix));
    }
}
