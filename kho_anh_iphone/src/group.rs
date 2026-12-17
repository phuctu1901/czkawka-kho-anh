//! Files that belong together on the device: a Live Photo (`IMG_1.HEIC` + `IMG_1.MOV`), RAW + JPEG pairs and
//! sidecars. A group lands in one folder and keeps one stem.

use std::collections::HashMap;

use crate::{DeviceItem, ItemKind, model::split_name};

/// Indexes into the item list, groups ordered by their first member, members in device order.
pub(crate) fn group_items(items: &[DeviceItem]) -> Vec<Vec<usize>> {
    let mut parents: Vec<usize> = (0..items.len()).collect();
    join_same_stem(items, &mut parents);
    join_reported_relations(items, &mut parents);

    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut group_of_root: HashMap<usize, usize> = HashMap::new();
    for index in 0..items.len() {
        let root = find(&mut parents, index);
        let group = *group_of_root.entry(root).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        if let Some(members) = groups.get_mut(group) {
            members.push(index);
        }
    }
    groups
}

/// The member whose date and name lead the group: the photo of a Live Photo, else the video.
pub(crate) fn primary<'a>(members: impl IntoIterator<Item = &'a DeviceItem>) -> Option<&'a DeviceItem> {
    members.into_iter().min_by_key(|item| match item.kind {
        ItemKind::Image => 0,
        ItemKind::Video => 1,
        ItemKind::Sidecar | ItemKind::Other => 2,
    })
}

fn find(parents: &mut [usize], index: usize) -> usize {
    let mut root = index;
    while let Some(&parent) = parents.get(root)
        && parent != root
    {
        root = parent;
    }
    if let Some(slot) = parents.get_mut(index) {
        *slot = root;
    }
    root
}

fn union(parents: &mut [usize], a: usize, b: usize) {
    let (a, b) = (find(parents, a), find(parents, b));
    // The earlier item stays the root so group order follows device order.
    let (keep, merge) = if a <= b { (a, b) } else { (b, a) };
    if let Some(slot) = parents.get_mut(merge) {
        *slot = keep;
    }
}

fn join_same_stem(items: &[DeviceItem], parents: &mut [usize]) {
    let mut first_with_stem: HashMap<(String, String), usize> = HashMap::new();
    for (index, item) in items.iter().enumerate() {
        let key = (item.folder.to_lowercase(), split_name(&item.name).0.to_lowercase());
        let first = *first_with_stem.entry(key).or_insert(index);
        union(parents, first, index);
    }
}

fn join_reported_relations(items: &[DeviceItem], parents: &mut [usize]) {
    let index_of_id: HashMap<u64, usize> = items.iter().enumerate().map(|(index, item)| (item.id, index)).collect();
    for (index, item) in items.iter().enumerate() {
        for related in [item.sidecar_of, item.paired_raw].into_iter().flatten() {
            if let Some(&other) = index_of_id.get(&related) {
                union(parents, index, other);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u64, folder: &str, name: &str) -> DeviceItem {
        DeviceItem {
            id,
            name: name.to_string(),
            size: 1,
            created: None,
            modified: None,
            uti: None,
            folder: folder.to_string(),
            kind: ItemKind::from_name(name),
            sidecar_of: None,
            paired_raw: None,
        }
    }

    #[test]
    fn live_photo_halves_share_a_group() {
        let items = [
            item(1, "DCIM/100APPLE", "IMG_0001.HEIC"),
            item(2, "DCIM/100APPLE", "IMG_0002.JPG"),
            item(3, "DCIM/100APPLE", "IMG_0001.MOV"),
            item(4, "DCIM/100APPLE", "img_0001.aae"),
        ];
        assert_eq!(group_items(&items), vec![vec![0, 2, 3], vec![1]]);
    }

    #[test]
    fn same_stem_in_another_folder_is_another_group() {
        let items = [
            item(1, "DCIM/100APPLE", "IMG_0001.HEIC"),
            item(2, "DCIM/101APPLE", "IMG_0001.MOV"),
        ];
        assert_eq!(group_items(&items), vec![vec![0], vec![1]]);
    }

    #[test]
    fn reported_relations_join_different_stems() {
        let mut edited = item(1, "DCIM/100APPLE", "IMG_E0001.HEIC");
        edited.paired_raw = Some(3);
        let mut sidecar = item(2, "DCIM/100APPLE", "IMG_O0001.AAE");
        sidecar.sidecar_of = Some(1);
        let items = [edited, sidecar, item(3, "DCIM/100APPLE", "IMG_0001.DNG")];
        assert_eq!(group_items(&items), vec![vec![0, 1, 2]]);
    }

    #[test]
    fn the_photo_leads_a_live_photo() {
        let items = [
            item(1, "DCIM/100APPLE", "IMG_0001.MOV"),
            item(2, "DCIM/100APPLE", "IMG_0001.HEIC"),
        ];
        assert_eq!(primary(&items).map(|item| item.id), Some(2));
    }
}
