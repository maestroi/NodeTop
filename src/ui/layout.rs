/// Choose which sections fit in `height` rows (excluding header/footer),
/// dropping lowest-priority sections first. Returns section ids in order.
pub fn visible_sections(desired: &[(&'static str, usize)], height: u16) -> Vec<&'static str> {
    let mut kept: Vec<(&'static str, usize)> = desired.to_vec();
    let budget = height.saturating_sub(4) as usize; // header 3 + footer 1
                                                    // Drop order: least critical first. In the details view the
                                                    // ungrouped process table goes before GPU/thermals, so small
                                                    // terminals still show the hardware detail `d` was pressed for.
    for id in ["processes", "storage", "network", "thermals", "gpu"] {
        if kept.iter().map(|(_, h)| h).sum::<usize>() > budget {
            kept.retain(|(name, _)| *name != id);
        }
    }
    kept.into_iter().map(|(id, _)| id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_everything_when_roomy() {
        let d = [("cpu", 4), ("memory", 4), ("gpu", 5), ("processes", 7)];
        assert_eq!(
            visible_sections(&d, 48),
            vec!["cpu", "memory", "gpu", "processes"]
        );
    }

    #[test]
    fn drops_low_priority_on_short_terminal() {
        let d = [
            ("cpu", 4),
            ("memory", 4),
            ("gpu", 5),
            ("thermals", 6),
            ("storage", 6),
            ("network", 5),
            ("processes", 7),
        ];
        // 24 rows -> budget 20; processes, storage and network drop,
        // keeping the hardware detail (cpu, memory, gpu, thermals).
        let got = visible_sections(&d, 24);
        assert!(got.contains(&"cpu") && got.contains(&"memory") && got.contains(&"gpu"));
        assert!(got.contains(&"thermals"));
        assert!(!got.contains(&"processes") && !got.contains(&"storage"));
    }
}
