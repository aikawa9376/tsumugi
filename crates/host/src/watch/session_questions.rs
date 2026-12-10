//! Read active choices on demand, without opening a conversation watch.

use super::Watched;

pub(super) async fn watch(watched: Watched) {
    let mut reads = watched.host().question_reads();
    loop {
        reads.borrow_and_update();
        let targets = watched.host().pending_session_questions();
        for target in targets {
            if !watched.host().needs_session_question(&target) {
                continue;
            }
            let active = crate::questions::read(&target.session).await;
            let mut host = watched.host();
            let sent = host.record_session_question(&target, || {
                crate::waits::observe_question_at(&target.session.id, target.wait, active)
            });
            watched.send(sent);
        }
        if reads.changed().await.is_err() {
            return;
        }
    }
}
