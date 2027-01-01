//! Les tours déjà dits : chacun ne se dit qu’une fois.

use std::collections::VecDeque;


#[derive(Debug, Default)]
pub(super) struct Turns {
    pub(super) told: VecDeque<(String, String)>,
    pub(super) said: VecDeque<(String, String)>,
    /// Le tour qu’on annonce : ses nouvelles le gardent.
    pub(super) announcing: Option<String>,
}
