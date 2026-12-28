#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_threads_contribute_children_and_a_missing_list_keeps_known_processes() {
        let dir = tempfile::tempdir().unwrap();
        for (thread, children) in [("1/task/1", "2 3"), ("1/task/4", "5"), ("5/task/5","6 1")] {
            let path = dir.path().join(thread);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("children"), children).unwrap();
        }
        assert_eq!(descendants(dir.path(), [1,7]), [1,2,3,5,6,7].map(Pid::from_u32).into_iter().collect());
    }

    #[test]
    fn only_recent_samples_cover_a_second_reader_and_discovery_is_periodic() {
        let now = Instant::now();
        let a = Target {id:"a".into(), ..Default::default()};
        let b = Target {id:"b".into(), ..Default::default()};
        let mut schedule = Schedule::default();
        assert!(schedule.full_due(now));
        schedule.full = Some(now);
        schedule.record(now, &[a.clone(),b]);
        assert!(schedule.covers(now, std::slice::from_ref(&a)));
        assert!(!schedule.covers(now, &[Target::default()]));
        assert!(!schedule.covers(now+REUSE, &[a]));
        assert!(!schedule.full_due(now+REUSE));
        assert!(schedule.full_due(now+DISCOVER));
    }
}
