use std::collections::BTreeMap;
use std::sync::Arc;

use acss::properties::custom::Name;
use acss::style::CustomMap;

const NAMES: &[&str] = &["--a", "--b", "--c", "--d"];
const VALUES: &[Option<&str>] = &[Some("1"), Some("2"), Some(""), None];

type Model = BTreeMap<String, Option<String>>;

fn model_of(map: &CustomMap) -> Model {
    map.to_map().into_iter().map(|(k, v)| (k.as_str().to_owned(), v.map(|v| v.to_string()))).collect()
}

pub fn custom_map(data: &[u8]) {
    let mut bytes = data.iter().copied();
    let mut maps: Vec<(Arc<CustomMap>, Model)> = vec![(Arc::new(CustomMap::new()), Model::new())];
    while let Some(pick) = bytes.next() {
        let parent_index = if pick & 1 == 0 { maps.len() - 1 } else { usize::from(pick >> 1) % maps.len() };
        let Some((parent, parent_model)) = maps.get(parent_index).cloned() else { return };
        let mut map = CustomMap::over(&parent);
        let mut model = parent_model.clone();
        let writes = bytes.next().map_or(0, |b| b % 6);
        for _ in 0..writes {
            let Some(op) = bytes.next() else { break };
            let name = NAMES[usize::from(op) % NAMES.len()];
            if op & 0x80 == 0 {
                let value = VALUES[usize::from(op >> 2) % VALUES.len()];
                map.insert(Name::new(name), value.map(Arc::from));
                model.insert(name.to_owned(), value.map(str::to_owned));
            } else {
                let removed = map.remove(&Name::new(name)).map(|v| v.map(|v| v.to_string()));
                assert_eq!(removed, model.remove(name), "remove {name}");
            }
            for n in NAMES {
                let got = map.get(&Name::new(n)).map(|v| v.as_ref().map(|v| v.to_string()));
                assert_eq!(got, model.get(*n).cloned(), "get {n}");
            }
        }
        assert_eq!(model_of(&map), model);
        assert_eq!(map == *parent, model == parent_model, "equality with the parent");
        assert_eq!(map.is_empty(), model.is_empty());
        if map.adds_nothing_to(&parent) {
            assert_eq!(model, parent_model, "a layer that adds nothing must equal its parent");
            maps.push((parent, model));
        } else {
            maps.push((Arc::new(map), model));
        }
    }
}
