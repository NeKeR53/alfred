//! Les liens suivis depuis la pop-up ou la grande vue.

use crate::kernel::error::AppResult;

/// Ce lien mène hors d’Alfred.
pub(in crate::pill) fn leaves(url: &str) -> bool {
    crate::platform::links::leaves(url)
}

pub(in crate::pill) async fn open(url: &str) -> AppResult<()> {
    crate::platform::links::open(url).await
}
