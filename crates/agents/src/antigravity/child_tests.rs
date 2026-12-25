use super::{past::transcript_path, subagents::Behind, transcript::Transcript};
use crate::{ConversationReader, Followed, WorkBehind, testing::append};
use rusqlite::Connection;
use tsumugi_model::subagents::{Standing, Step};

#[test]
fn a_child_can_wait_and_finish_between_parent_turns_and_stale_records_expire() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut reader = Transcript::open(root.into(), "parent".into(), root, root);
    let mut behind = Behind::new(root.into(), "parent".into());
    assert_eq!(behind.follow(), Followed::default());
    let db = Connection::open(root.join("conversation_summaries.db")).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL;
        CREATE TABLE conversation_summaries(conversation_id TEXT,parent_conversation_id TEXT,spawner_conversation_id TEXT,agent_name TEXT,status TEXT,killed INTEGER,not_fully_idle INTEGER,has_waiting_steps INTEGER,last_modified_time TEXT);
        INSERT INTO conversation_summaries VALUES
        ('a','','parent','self','CASCADE_RUN_STATUS_IDLE',0,1,1,CURRENT_TIMESTAMP),
        ('b','parent','','self','CASCADE_RUN_STATUS_ERROR',0,0,0,CURRENT_TIMESTAMP),
        ('c','parent','','Audit','CASCADE_RUN_STATUS_RUNNING',1,1,0,CURRENT_TIMESTAMP),
        ('d','parent','','Old','CASCADE_RUN_STATUS_RUNNING',0,1,1,'2001-01-01'),
        ('e','other','','Extra','CASCADE_RUN_STATUS_BUSY',0,1,0,CURRENT_TIMESTAMP);").unwrap();
    let path = |id| {
        let p = transcript_path(root, id);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        p
    };
    append(
        &path("parent"),
        r#"{"type":"PLANNER_RESPONSE","tool_calls":[{"name":"invoke_subagent","args":{"Prompt":"\"Read notes\"","Role":"\"Reviewer\"","TypeName":"\"self\""}},{"name":"read_file","args":{}},{"name":"invoke_subagent","args":{"Prompt":"\"Check totals\"","Role":"\"Accountant\"","TypeName":"\"self\""}}]}
{"type":"GENERIC","status":"DONE","created_at":"2025-01-01T00:00:01Z","content":"Created At: earlier\nCompleted At: later\nCreated the following subagent:\n{\n  \"conversationId\":  \"b\",\n  \"logAbsoluteUri\": \"example\"\n}\nReport pending"}
{"type":"GENERIC","status":"DONE","content":"Notes"}
{"type":"GENERIC","status":"DONE","created_at":"2025-01-01T00:00:02Z","content":"Created the following subagent:\n{\"conversationId\": \"a\"}\nReport pending"}
"#,
    );
    append(
        &path("a"),
        r#"{"type":"PLANNER_RESPONSE","tool_calls":[{"name":"read_file","args":{}}]}
{"type":"PLANNER_RESPONSE","content":"Three"}"#,
    );
    assert_eq!(
        behind.follow(),
        Followed {
            running: true,
            asking: true
        }
    );
    let list = reader.read().agents;
    assert_eq!(list.len(), 4);
    assert_eq!(list[0].prompt, "Check totals");
    assert_eq!(list[0].description, "Accountant");
    assert_eq!(list[0].kind.as_deref(), Some("self"));
    assert_eq!(list[0].started_ms, Some(1735689602000));
    let b = list.iter().find(|a| a.call == "b").unwrap();
    assert_eq!(b.description, "Reviewer");
    assert_eq!(b.prompt, "Read notes");
    assert_eq!(b.started_ms, Some(1735689601000));
    assert_eq!(
        list.iter().find(|a| a.call == "c").unwrap().description,
        "Audit"
    );
    assert!(matches!(list[0].steps.as_slice(),[Step::Tool{name,..}] if name=="read_file"));
    for (id, state) in [
        ("a", Standing::Running),
        ("b", Standing::Failed),
        ("c", Standing::Stopped),
        ("d", Standing::Stopped),
    ] {
        assert_eq!(
            list.iter()
                .find(|a| a.id.as_deref() == Some(id))
                .unwrap()
                .standing,
            state
        );
    }
    append(&path("a"), "\n");
    db.execute_batch("UPDATE conversation_summaries SET status='CASCADE_RUN_STATUS_IDLE',not_fully_idle=0,has_waiting_steps=0 WHERE conversation_id='a'").unwrap();
    assert_eq!(behind.follow(), Followed::default());
    let list = reader.read().agents;
    let a = list.iter().find(|a| a.id.as_deref() == Some("a")).unwrap();
    assert_eq!(a.standing, Standing::Done);
    assert_eq!(a.steps.last(), Some(&Step::Said("Three".into())));
    db.execute_batch("DROP TABLE conversation_summaries; CREATE TABLE conversation_summaries(conversation_id TEXT)").unwrap();
    assert!(reader.read().agents.is_empty());
}

#[test]
fn missing_files_do_not_create_a_database_and_a_busy_database_is_retried() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut behind = Behind::new(root.into(), "parent".into());
    let path = root.join("conversation_summaries.db");
    assert_eq!(behind.follow(), Followed::default());
    assert!(!path.exists());
    let db = Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TABLE conversation_summaries AS SELECT
        'child' AS conversation_id,'parent' AS parent_conversation_id,'' AS spawner_conversation_id,
        'Read' AS agent_name,'CASCADE_RUN_STATUS_BUSY' AS status,0 AS killed,0 AS not_fully_idle,
        0 AS has_waiting_steps,CURRENT_TIMESTAMP AS last_modified_time;
        BEGIN EXCLUSIVE;",
    )
    .unwrap();
    assert_eq!(behind.follow(), Followed::default());
    db.execute_batch("ROLLBACK").unwrap();
    assert!(behind.follow().running);
}
