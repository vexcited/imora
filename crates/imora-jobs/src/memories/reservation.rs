//! gallery's `reservation.util`: which photos each memory visible on a day keeps, so no photo
//! shows in two of them.

use std::collections::HashSet;

use super::curation::js_cmp;

/// `ReservableMemory`.
#[derive(Clone, Debug)]
pub struct Reservable {
    pub id: String,
    pub asset_ids: Vec<String>,
    /// higher claims first.
    pub priority: f64,
    /// fewest assets the memory may keep.
    pub floor: usize,
    /// false for a memory that claims but is never stripped or deleted.
    pub managed: bool,
}

/// `ReservationPlan`.
#[derive(Debug, Default, PartialEq)]
pub struct Plan {
    pub strip: Vec<(String, Vec<String>)>,
    pub remove: Vec<String>,
}

/// `planReservation`: greedy, highest priority first. a memory below its floor is removed and
/// claims nothing.
pub fn plan(memories: &[Reservable]) -> Plan {
    let mut ordered: Vec<&Reservable> = memories.iter().collect();
    ordered.sort_by(|left, right| {
        right
            .priority
            .partial_cmp(&left.priority)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| js_cmp(&left.id, &right.id))
    });

    let mut claimed: HashSet<&str> = HashSet::new();
    let mut plan = Plan::default();
    for memory in ordered {
        let mut seen = HashSet::new();
        let unique: Vec<&str> = memory.asset_ids.iter().map(String::as_str).filter(|id| seen.insert(*id)).collect();

        if !memory.managed {
            claimed.extend(unique);
            continue;
        }

        let keep: Vec<&str> = unique.iter().copied().filter(|id| !claimed.contains(id)).collect();
        if keep.len() < memory.floor {
            plan.remove.push(memory.id.clone());
            continue;
        }

        let dropped: Vec<String> =
            unique.iter().filter(|id| claimed.contains(*id)).map(|id| (*id).to_owned()).collect();
        if !dropped.is_empty() {
            plan.strip.push((memory.id.clone(), dropped));
        }
        claimed.extend(keep);
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory(id: &str, assets: &[&str], priority: f64, floor: usize, managed: bool) -> Reservable {
        Reservable { id: id.into(), asset_ids: assets.iter().map(|a| (*a).into()).collect(), priority, floor, managed }
    }

    fn strip(id: &str, assets: &[&str]) -> (String, Vec<String>) {
        (id.into(), assets.iter().map(|a| (*a).into()).collect())
    }

    #[test]
    fn plans_like_gallery() {
        assert_eq!(plan(&[]), Plan::default());
        assert_eq!(plan(&[memory("a", &["1", "2", "3"], 1000.0, 3, true)]), Plan::default());
        assert_eq!(plan(&[memory("a", &["1", "2"], 1000.0, 3, true)]).remove, ["a"]);
        let disjoint = [memory("a", &["1", "2"], 200.0, 1, true), memory("b", &["3", "4"], 100.0, 1, true)];
        assert_eq!(plan(&disjoint), Plan::default());
        let shared = [memory("high", &["1", "2"], 200.0, 1, true), memory("low", &["2", "3", "4"], 100.0, 1, true)];
        assert_eq!(plan(&shared), Plan { strip: vec![strip("low", &["2"])], remove: vec![] });
        let under = [memory("high", &["1", "2"], 200.0, 1, true), memory("low", &["1", "2"], 100.0, 2, true)];
        assert_eq!(plan(&under), Plan { strip: vec![], remove: vec!["low".into()] });
        let released = [
            memory("a", &["1"], 300.0, 1, true),
            memory("b", &["1", "2"], 200.0, 2, true),
            memory("c", &["2", "3"], 100.0, 2, true),
        ];
        assert_eq!(plan(&released), Plan { strip: vec![], remove: vec!["b".into()] });
        assert_eq!(plan(&[memory("a", &["1"], 1000.0, 5, false)]), Plan::default());
        let pinned = [
            memory("managed", &["1", "2", "3"], 1_000_300.0, 1, true),
            memory("pinned", &["1"], 2_000_000.0, 1, false),
        ];
        assert_eq!(plan(&pinned), Plan { strip: vec![strip("managed", &["1"])], remove: vec![] });
        let both = [memory("a", &["1", "2"], 2_000_000.0, 1, false), memory("b", &["1", "2"], 2_000_000.0, 1, false)];
        assert_eq!(plan(&both), Plan::default());
        let tie = [memory("zzz", &["1", "3"], 100.0, 1, true), memory("aaa", &["1", "2"], 100.0, 1, true)];
        assert_eq!(plan(&tie), Plan { strip: vec![strip("zzz", &["1"])], remove: vec![] });
        let yields = [memory("rule", &["1"], 1_000_000.0, 1, true), memory("otd", &["1", "2"], 0.0, 1, true)];
        assert_eq!(plan(&yields).strip, [strip("otd", &["1"])]);
        assert_eq!(plan(&[memory("a", &[], 1000.0, 1, true)]).remove, ["a"]);
        assert_eq!(plan(&[memory("a", &["1", "1", "1"], 1000.0, 2, true)]).remove, ["a"]);
        assert_eq!(plan(&[memory("a", &[], 1000.0, 0, true)]), Plan::default());
        let empty = [memory("a", &[], 1000.0, 1, true), memory("b", &[], 1000.0, 1, true)];
        assert_eq!(plan(&empty), Plan { strip: vec![], remove: vec!["a".into(), "b".into()] });
        let exact = [memory("high", &["1"], 200.0, 1, true), memory("low", &["1", "2", "3"], 100.0, 2, true)];
        assert_eq!(plan(&exact), Plan { strip: vec![strip("low", &["1"])], remove: vec![] });
        let saved = [memory("rule", &["1", "2"], 1_000_330.0, 1, true), memory("saved", &["1"], 2_000_000.0, 3, false)];
        assert_eq!(plan(&saved), Plan { strip: vec![strip("rule", &["1"])], remove: vec![] });
        let order = [memory("b-unmanaged", &["1"], 100.0, 1, false), memory("a-managed", &["1"], 100.0, 1, true)];
        assert_eq!(plan(&order), Plan::default());
    }
}
