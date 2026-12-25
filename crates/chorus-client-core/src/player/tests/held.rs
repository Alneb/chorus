//! Queue edits a server doesn't take because the sign-in ended.

use super::*;

/// A server whose sign-in ended, until `let_in`.
#[derive(Debug, Default)]
struct Locked {
    server: Strict,
    let_in: Arc<AtomicBool>,
}

impl QueueRemote for Locked {
    fn edit(&self, edit: Edit) -> BoxFuture<'static, Result<QueueDto, QueueEditError>> {
        if self.let_in.load(Ordering::SeqCst) {
            return self.server.edit(edit);
        }
        let ended = crate::api::Failure::Status {
            status: reqwest::StatusCode::UNAUTHORIZED,
            message: "sign in".into(),
            retry_after: None,
        };
        Box::pin(async move { Err(QueueEditError::Failed(ended)) })
    }
}

/// Signed in again, the edits made meanwhile, and all after them, stayed on the phone until the app was restarted.
#[tokio::test]
async fn edits_held_for_a_sign_in_are_sent_after_it() {
    let locked = Locked::default();
    let (queue, let_in) = (locked.server.queue.clone(), locked.let_in.clone());
    let mut r = rig_remote(Arc::new(locked), None);
    r.send(Command::Edit(QueueOp::Append { tracks: tracks(&[1, 2]) })).await;
    r.until("it is said", |s| s.pending_edits == 1 && s.error.as_ref().is_some_and(|e| e.contains("log in"))).await;
    let_in.store(true, Ordering::SeqCst);
    let theirs = dto_of(&queue.lock().unwrap());
    r.send(Command::Adopt(theirs)).await;
    let s = r.until("they are sent", |s| s.pending_edits == 0).await;
    assert_eq!((shown(&s), s.error), (vec![1, 2], None));
    assert_eq!(queue.lock().unwrap().entries().len(), 2);
}
