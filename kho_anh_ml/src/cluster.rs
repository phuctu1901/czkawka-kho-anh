//! Grouping face embeddings into people, following Immich's facial recognition job.

use rayon::prelude::*;

use crate::l2_normalize;

/// Immich's default maximum cosine distance between faces of one person.
pub const DEFAULT_MAX_DISTANCE: f32 = 0.5;
/// Immich's default minimum number of faces (including the face itself) to create a new person.
pub const DEFAULT_MIN_FACES: usize = 3;

/// Where one new face belongs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaceAssignment {
    /// Closest existing person, by centroid, within the distance limit.
    Existing(i64),
    /// Index of a new person formed by this call; equal indices mean the same new person.
    NewCluster(usize),
    /// Not close enough to anyone yet; pass the face again in a later call so it can join a person.
    Unassigned,
}

/// Assigns faces to people.
///
/// 1. A face whose cosine distance (`1 - cosine similarity`) to the nearest person centroid is below
///    `max_distance` joins that person.
/// 2. The remaining faces are clustered DBSCAN-style: a face with at least `min_faces` faces (itself included)
///    within `max_distance` is a core face; connected core faces and their neighbours form a new person.
///    Everything else stays [`FaceAssignment::Unassigned`].
///
/// `people` holds `(person id, centroid embedding)`; the centroid is the mean of the person's face embeddings
/// (normalization is not required). Clustering compares unassigned faces pairwise, O(n²) dot products
/// spread over the rayon pool.
pub fn cluster_faces(
    new_faces: &[Vec<f32>],
    people: &[(i64, Vec<f32>)],
    max_distance: f32,
    min_faces: usize,
) -> Vec<FaceAssignment> {
    let faces: Vec<Vec<f32>> = new_faces.par_iter().map(|face| normalized(face)).collect();
    let centroids: Vec<(i64, Vec<f32>)> = people
        .iter()
        .map(|(id, centroid)| (*id, normalized(centroid)))
        .collect();
    let min_similarity = 1.0 - max_distance;

    let mut assignments: Vec<FaceAssignment> = faces
        .par_iter()
        .map(|face| {
            centroids
                .iter()
                .map(|(id, centroid)| (*id, dot(face, centroid)))
                .filter(|&(_, similarity)| similarity > min_similarity)
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map_or(FaceAssignment::Unassigned, |(id, _)| FaceAssignment::Existing(id))
        })
        .collect();

    let pending: Vec<usize> = (0..faces.len())
        .filter(|&i| assignments.get(i) == Some(&FaceAssignment::Unassigned))
        .collect();
    let pending_faces: Vec<&[f32]> = pending
        .iter()
        .filter_map(|&i| faces.get(i).map(Vec::as_slice))
        .collect();
    for (local, cluster) in dbscan(&pending_faces, min_similarity, min_faces)
        .into_iter()
        .enumerate()
    {
        if let (Some(cluster), Some(&index)) = (cluster, pending.get(local))
            && let Some(slot) = assignments.get_mut(index)
        {
            *slot = FaceAssignment::NewCluster(cluster);
        }
    }
    assignments
}

/// DBSCAN over unit vectors with "neighbour" meaning similarity above `min_similarity`.
/// Returns the cluster index of every point, `None` for noise.
fn dbscan(points: &[&[f32]], min_similarity: f32, min_points: usize) -> Vec<Option<usize>> {
    let neighbours: Vec<Vec<usize>> = (0..points.len())
        .into_par_iter()
        .map(|i| {
            let point = points.get(i).copied().unwrap_or_default();
            points
                .iter()
                .enumerate()
                .filter(|&(j, other)| j != i && dot(point, other) > min_similarity)
                .map(|(j, _)| j)
                .collect()
        })
        .collect();
    let is_core = |i: usize| neighbours.get(i).map_or(0, Vec::len) + 1 >= min_points;

    let mut labels: Vec<Option<usize>> = vec![None; points.len()];
    let mut next_cluster = 0;
    for start in 0..points.len() {
        if labels.get(start).copied().flatten().is_some() || !is_core(start) {
            continue;
        }
        let cluster = next_cluster;
        next_cluster += 1;
        let mut stack = vec![start];
        while let Some(point) = stack.pop() {
            let Some(label) = labels.get_mut(point) else { continue };
            if label.is_some() {
                continue;
            }
            *label = Some(cluster);
            if is_core(point) {
                let unlabeled = neighbours
                    .get(point)
                    .into_iter()
                    .flatten()
                    .filter(|&&n| labels.get(n).copied().flatten().is_none());
                stack.extend(unlabeled);
            }
        }
    }
    labels
}

fn normalized(vector: &[f32]) -> Vec<f32> {
    let mut copy = vector.to_vec();
    l2_normalize(&mut copy);
    copy
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Unit vector at `degrees` in the plane; cosine distance between angles a and b is `1 - cos(a - b)`.
    fn at(degrees: f32) -> Vec<f32> {
        let radians = degrees.to_radians();
        vec![radians.cos(), radians.sin()]
    }

    #[test]
    fn faces_join_nearest_existing_person() {
        let people = vec![(7, at(0.0)), (9, at(90.0))];
        let result = cluster_faces(&[at(10.0), at(80.0), at(200.0)], &people, 0.5, 3);
        assert_eq!(
            result,
            [
                FaceAssignment::Existing(7),
                FaceAssignment::Existing(9),
                FaceAssignment::Unassigned
            ]
        );
    }

    #[test]
    fn centroids_need_not_be_normalized() {
        let people = vec![(1, vec![10.0, 0.0])];
        assert_eq!(
            cluster_faces(&[at(5.0)], &people, 0.5, 3),
            [FaceAssignment::Existing(1)]
        );
    }

    #[test]
    fn dense_group_becomes_new_person_and_sparse_face_stays_unassigned() {
        // Three faces within 10 degrees (distance < 0.02) form a person; the lone face far away is noise.
        let faces = [at(100.0), at(105.0), at(110.0), at(280.0)];
        let result = cluster_faces(&faces, &[], 0.5, 3);
        assert_eq!(
            result,
            [
                FaceAssignment::NewCluster(0),
                FaceAssignment::NewCluster(0),
                FaceAssignment::NewCluster(0),
                FaceAssignment::Unassigned
            ]
        );
    }

    #[test]
    fn two_faces_are_not_enough_for_a_person() {
        let result = cluster_faces(&[at(0.0), at(1.0)], &[], 0.5, 3);
        assert_eq!(result, [FaceAssignment::Unassigned, FaceAssignment::Unassigned]);
    }

    #[test]
    fn separate_groups_get_separate_clusters() {
        let faces = [at(0.0), at(200.0), at(2.0), at(202.0), at(4.0), at(204.0)];
        let result = cluster_faces(&faces, &[], 0.5, 3);
        assert_eq!(result[0], result[2]);
        assert_eq!(result[0], result[4]);
        assert_eq!(result[1], result[3]);
        assert_ne!(result[0], result[1]);
        assert!(result.iter().all(|r| matches!(r, FaceAssignment::NewCluster(_))));
    }

    #[test]
    fn border_face_joins_through_a_core_face() {
        // 0, 5 and 10 are core (two neighbours within 60 degrees each); 68 only reaches 10, so it is a border face.
        let faces = [at(0.0), at(5.0), at(10.0), at(68.0)];
        let result = cluster_faces(&faces, &[], 1.0 - 60.0_f32.to_radians().cos(), 3);
        assert!(result.iter().all(|r| *r == FaceAssignment::NewCluster(0)), "{result:?}");
    }

    #[test]
    fn existing_people_take_priority_over_new_clusters() {
        let faces = [at(0.0), at(1.0), at(2.0), at(3.0)];
        let result = cluster_faces(&faces, &[(42, at(1.5))], 0.5, 3);
        assert!(result.iter().all(|r| *r == FaceAssignment::Existing(42)));
    }
}
