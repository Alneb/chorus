//! What the user thinks of songs, albums and artists: likes, stars, ratings and exclusions, and the journal of
//! their changes.

use chorus_domain::id::{ArtistUid, EventUid, RecordingUid, ReleaseGroupUid, ReleaseUid};
use chorus_domain::like::Feeling;
use chorus_domain::rating::{ExclusionScope, Stars};
use chorus_wire::likes::{LikeDto, LikeIn, LikeOut};
use chorus_wire::per_user::{
    ExclusionDto, ExclusionOut, MarkEventDto, MarkPage, RatingDto, RatingIn, RatingOut, StarDto, StarOut,
};
use reqwest::Method;

use super::{Api, Failure, page_query};

/// What a star can be on (songs are liked, not starred).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StarOn {
    ReleaseGroup(ReleaseGroupUid),
    /// Stands for its release group.
    Release(ReleaseUid),
    Artist(ArtistUid),
}

impl StarOn {
    fn path(self) -> String {
        match self {
            Self::ReleaseGroup(id) => format!("release_group/{id}"),
            Self::Release(id) => format!("release/{id}"),
            Self::Artist(id) => format!("artist/{id}"),
        }
    }
}

/// What a rating or an exclusion can be on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkOn {
    Recording(RecordingUid),
    ReleaseGroup(ReleaseGroupUid),
    /// Stands for its release group.
    Release(ReleaseUid),
    Artist(ArtistUid),
}

impl MarkOn {
    fn path(self) -> String {
        match self {
            Self::Recording(id) => format!("recording/{id}"),
            Self::ReleaseGroup(id) => format!("release_group/{id}"),
            Self::Release(id) => format!("release/{id}"),
            Self::Artist(id) => format!("artist/{id}"),
        }
    }
}

impl Api {
    /// Love or hate a recording, or (`None`) clear the feeling.
    pub async fn set_like(&self, recording: RecordingUid, feeling: Option<Feeling>) -> Result<LikeOut, Failure> {
        match feeling {
            Some(feeling) => {
                let body = LikeIn { feeling };
                self.send(Method::PUT, &format!("api/likes/{recording}"), Some(&body)).await
            }
            None => self.send::<(), _>(Method::DELETE, &format!("api/likes/{recording}"), None).await,
        }
    }

    /// The user's likes, newest first.
    pub async fn likes(&self, limit: u32) -> Result<Vec<LikeDto>, Failure> {
        self.get(&format!("api/likes?limit={limit}")).await
    }

    /// The user's album and artist stars, newest first.
    pub async fn stars(&self) -> Result<Vec<StarDto>, Failure> {
        self.get("api/stars").await
    }

    /// Star (`on`) or unstar an album or artist. A release's star lands on its release group.
    pub async fn set_star(&self, target: StarOn, on: bool) -> Result<StarOut, Failure> {
        let method = if on { Method::PUT } else { Method::DELETE };
        self.send::<(), _>(method, &format!("api/stars/{}", target.path()), None).await
    }

    /// The user's ratings.
    pub async fn ratings(&self) -> Result<Vec<RatingDto>, Failure> {
        self.get("api/ratings").await
    }

    /// Rate (`Some`) or clear the rating of a target. A release's rating lands on its group.
    pub async fn set_rating(&self, target: MarkOn, stars: Option<Stars>) -> Result<RatingOut, Failure> {
        let path = format!("api/ratings/{}", target.path());
        match stars {
            Some(stars) => self.send(Method::PUT, &path, Some(&RatingIn { stars })).await,
            None => self.send::<(), _>(Method::DELETE, &path, None).await,
        }
    }

    /// The user's exclusions, in one scope or (`None`) in all of them.
    pub async fn exclusions(&self, scope: Option<ExclusionScope>) -> Result<Vec<ExclusionDto>, Failure> {
        match scope {
            Some(s) => self.get(&format!("api/exclusions?scope={s}")).await,
            None => self.get("api/exclusions").await,
        }
    }

    /// Keep a target out of `scope` (`on`), or let it back in.
    pub async fn set_exclusion(
        &self,
        target: MarkOn,
        scope: ExclusionScope,
        on: bool,
    ) -> Result<ExclusionOut, Failure> {
        let method = if on { Method::PUT } else { Method::DELETE };
        self.send::<(), _>(method, &format!("api/exclusions/{}?scope={scope}", target.path()), None).await
    }

    /// The user's own journal of mark changes (likes, stars, ratings, exclusions), newest first.
    pub async fn my_journal(&self, before: Option<EventUid>, limit: Option<u32>) -> Result<MarkPage, Failure> {
        self.get(&format!("api/me/journal{}", page_query(before, limit))).await
    }

    /// Take back one of the user's own mark changes (refused once undone or changed since).
    pub async fn undo_my_change(&self, event: EventUid) -> Result<MarkEventDto, Failure> {
        self.send::<(), _>(Method::POST, &format!("api/me/journal/{event}/undo"), None).await
    }
}
