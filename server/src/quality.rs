//! How good, and so how large, the video is.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    /// 1280x720.
    #[default]
    High,
    /// 640x360, for slow connections.
    Low,
}
