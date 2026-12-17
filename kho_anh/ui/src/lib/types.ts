// Types mirroring the backend contract (plans/261217-1339-kho-anh-viewer/api-contract.md).

export type AssetKind = 'image' | 'video';

export interface AssetSummary {
  id: number;
  kind: AssetKind;
  /** Display width after EXIF orientation; 0 when unknown. */
  width: number;
  /** Display height after EXIF orientation; 0 when unknown. */
  height: number;
  /** Local date-time "YYYY-MM-DDTHH:MM:SS", null = undated. */
  takenAt: string | null;
  durationMs: number | null;
  favorite: boolean;
  broken: boolean;
  offline: boolean;
  livePhotoVideoId: number | null;
}

export interface AssetFilter {
  favorites?: boolean;
  albumId?: number;
  personId?: number;
  trashed?: boolean;
  undated?: boolean;
  kind?: AssetKind;
}

/** key "YYYY-MM" or "undated"; newest first, "undated" last. */
export interface TimelineBucket {
  key: string;
  count: number;
}

export type DateSource = 'exif' | 'fileName' | 'folderName' | 'modificationTime';

export interface AssetDetail extends AssetSummary {
  path: string;
  fileName: string;
  size: number;
  modifiedAt: string;
  dateSource: DateSource | null;
  make: string | null;
  model: string | null;
  lens: string | null;
  fNumber: number | null;
  exposureTime: number | null;
  iso: number | null;
  focalLength: number | null;
  latitude: number | null;
  longitude: number | null;
  trashedAt: string | null;
  albums: { id: number; name: string }[];
  people: { id: number; name: string | null; faceId: number }[];
}

export interface Album {
  id: number;
  name: string;
  count: number;
  coverId: number | null;
  updatedAt: string;
}

export interface Memory {
  year: number;
  yearsAgo: number;
  assets: AssetSummary[];
}

export interface MapPoint {
  id: number;
  lat: number;
  lon: number;
}

export interface Person {
  id: number;
  name: string | null;
  faceCount: number;
  coverFaceId: number;
  hidden: boolean;
}

export type IndexStage = 'idle' | 'scanning' | 'reading' | 'thumbnails' | 'faces' | 'clip';

export interface IndexStatus {
  roots: string[];
  running: boolean;
  stage: IndexStage;
  done: number;
  total: number;
  assetCount: number;
  lastIndexedAt: string | null;
}

export interface MlStatus {
  modelsReady: boolean;
  downloading: boolean;
  downloadedBytes: number;
  totalBytes: number;
  clipDone: number;
  facesDone: number;
  total: number;
  running: boolean;
  preparing: boolean;
}

export interface EmptyTrashResult {
  moved: number;
  errors: string[];
}

export type MediaKind = 'thumb' | 'preview' | 'original' | 'face';
