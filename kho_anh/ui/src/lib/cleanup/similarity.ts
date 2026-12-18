/**
 * `SimilarGroup` distances are Hamming distances between perceptual hashes. The backend hashes with a
 * 16×16 gradient hash, i.e. 256 bits; keep this in step with `HASH_SIZE` in `kho_anh/src/cleanup/similar.rs`.
 */
export const SIMILAR_HASH_BITS = 256;

/** 0 = identical hash → 100 %. */
export function similarityPercent(distance: number): number {
  const pct = Math.round((1 - distance / SIMILAR_HASH_BITS) * 100);
  return Math.min(100, Math.max(0, pct));
}
