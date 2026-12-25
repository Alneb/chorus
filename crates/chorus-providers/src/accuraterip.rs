//! `AccurateRip`: what other people's copies of an audio CD came to. Files that anybody may read, one for each disc.

use crate::http::{self, ProviderError};

const SERVICE: &str = "AccurateRip";
pub const DEFAULT_BASE_URL: &str = "https://www.accuraterip.com/accuraterip";
/// No answer is longer: 99 songs in a thousand pressings.
const LONGEST: usize = 1 << 20;

#[derive(Debug, Clone)]
pub struct AccurateRip {
    http: reqwest::Client,
    base: String,
}

impl AccurateRip {
    /// A client that names itself only `chorus/x.y`.
    pub fn new(base: &str) -> Result<Self, ProviderError> {
        Ok(Self { http: http::client()?, base: base.trim_end_matches('/').to_owned() })
    }

    /// The answer about the disc at `address`; `None`: nobody has sent in a copy of it.
    pub async fn answer(&self, address: &str) -> Result<Option<Vec<u8>>, ProviderError> {
        let failed = |e: reqwest::Error| ProviderError::from_transport(&e, SERVICE);
        let mut answer = self.http.get(format!("{}/{address}", self.base)).send().await.map_err(failed)?;
        match answer.status().as_u16() {
            200 => {}
            404 => return Ok(None),
            status => return Err(ProviderError::transient(format!("{SERVICE} answered {status}"))),
        }
        let mut whole = Vec::new();
        while let Some(piece) = answer.chunk().await.map_err(failed)? {
            whole.extend_from_slice(&piece);
            if whole.len() > LONGEST {
                return Err(ProviderError::permanent(format!("{SERVICE}'s answer is too long")));
            }
        }
        Ok(Some(whole))
    }
}
