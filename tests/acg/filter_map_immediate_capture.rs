use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    Low,
    High,
}

struct LogLevels {
    entries: BTreeMap<u32, Option<Level>>,
}

impl LogLevels {
    fn modules_on_for(&self, level: Level) -> BTreeSet<&u32> {
        self.entries.iter().filter_map(|(module, min_level)| {
            min_level.and_then(|min_level| {
                if level >= min_level {
                    Some(module)
                } else {
                    None
                }
            })
        }).collect()
    }
}

fn main() {
    let filters = LogLevels { entries: [(9, Some(Level::High)), (42, Some(Level::Low)), (7, None)].into_iter().collect() };
    let enabled = filters.modules_on_for(Level::Low);
    assert_eq!(enabled.len(), 1);
    assert_eq!(enabled.iter().next().copied(), Some(&42u32));
}
