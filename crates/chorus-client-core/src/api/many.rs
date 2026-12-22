//! Many reads in one request (API.md, "Many reads at once").

use chorus_wire::batch::{Batch, BatchAnswer};
use chorus_wire::likes::LikeDto;
use reqwest::Method;
use serde_json::value::RawValue;

use super::{Api, Failure, decode};

impl Api {
    /// `POST /api/batch`: the answers to at most 64 `/api/…` paths, in whatever order they come. One the server
    /// broke off before is missing.
    pub(crate) async fn read_many(&self, paths: &[String]) -> Result<Vec<BatchAnswer<Box<RawValue>>>, Failure> {
        let asked = Batch { get: paths.to_vec() };
        let body = self.call(Method::POST, self.at("api/batch")?, Some(&asked)).await?;
        body.split(|b| *b == b'\n').filter(|l| !l.is_empty()).map(|l| decode("api/batch", l)).collect()
    }

    /// The user's likes after the first `offset`, newest first. A server from before pages gives the first ones.
    pub(crate) async fn likes_from(&self, offset: usize, limit: u32) -> Result<Vec<LikeDto>, Failure> {
        self.get(&format!("api/likes?limit={limit}&offset={offset}")).await
    }
}
