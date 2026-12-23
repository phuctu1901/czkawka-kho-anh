// Every long-running background job in one list, for the shell's job indicator. Each feature store
// stays the owner of its status; this module only reads them and estimates the time left.
import { t } from '../i18n';
import { formatBytes } from '../utils/format';
import { backup } from './backup.svelte';
import { cleanup } from './cleanup.svelte';
import { library } from './library.svelte';
import { phone } from './phone.svelte';
import { wifi } from './wifi.svelte';

export type JobId = 'index' | 'ai' | 'import' | 'wifi' | 'backup' | 'restore' | 'cleanup';

export interface Job {
  id: JobId;
  /** What is running, e.g. "Sao lưu". */
  title: string;
  /** What it is doing right now, e.g. "Đang tải lên". */
  stage: string;
  /** 0..1, or `null` while the total is not known. */
  fraction: number | null;
  /** Progress in the job's own unit, e.g. "640 / 1.284 mục". */
  detail: string;
  /** Route of the page that owns the job (and its stop button). */
  path: string;
  /** Something the user must not do meanwhile, e.g. unplug the drive. */
  caution?: string;
}

/** Needs this much history before guessing, so the first seconds of a job don't produce nonsense. */
const ETA_MIN_ELAPSED_MS = 15_000;
const ETA_MIN_PROGRESS = 0.01;

interface Sample {
  key: string;
  at: number;
  fraction: number;
}

function ratio(done: number, total: number): number | null {
  return total > 0 ? Math.min(1, done / total) : null;
}

class Jobs {
  private samples = new Map<JobId, Sample>();
  /** Estimated seconds left per job; absent while there is not enough history. */
  eta = $state<Partial<Record<JobId, number>>>({});

  readonly list = $derived.by((): Job[] => {
    const out: Job[] = [];

    const index = library.status;
    const ml = library.ml;
    const aiBusy = !!ml && (ml.running || ml.downloading || ml.preparing);
    // The library scan reports the AI stages too; those belong to the AI job when it is reporting.
    if (index?.running && !(aiBusy && (index.stage === 'faces' || index.stage === 'clip'))) {
      out.push({
        id: 'index',
        // The watcher's own catching up is named for what it is, not as a scan the user started.
        title: index.catchUp === 'none' ? t.jobs.title.index : t.jobs.title[index.catchUp],
        stage: t.settings.stage[index.stage],
        fraction: ratio(index.done, index.total),
        detail: index.total > 0 ? t.jobs.files(index.done, index.total) : '',
        path: '/settings',
      });
    }

    if (ml && aiBusy) {
      const job: Job = { id: 'ai', title: t.jobs.title.ai, stage: '', fraction: null, detail: '', path: '/settings' };
      if (ml.downloading) {
        job.stage = t.jobs.aiDownloading;
        job.fraction = ratio(ml.downloadedBytes, ml.totalBytes);
        job.detail = ml.totalBytes > 0 ? `${formatBytes(ml.downloadedBytes)} / ${formatBytes(ml.totalBytes)}` : '';
      } else if (ml.preparing) {
        job.stage = t.jobs.aiPreparing;
      } else {
        job.stage = t.jobs.aiAnalyzing;
        job.fraction = ratio(ml.clipDone + ml.facesDone, ml.total * 2);
        job.detail = ml.total > 0 ? t.jobs.photos(Math.min(ml.clipDone, ml.facesDone), ml.total) : '';
      }
      out.push(job);
    }

    const imp = phone.status;
    if (imp?.running) {
      out.push({
        id: 'import',
        title: t.jobs.title.import,
        stage: t.phone.stage[imp.stage],
        fraction: imp.totalBytes > 0 ? ratio(imp.doneBytes, imp.totalBytes) : ratio(imp.done, imp.total),
        detail: imp.total > 0 ? t.phone.progress(imp.done, imp.total) : '',
        path: '/iphone',
        caution: t.phone.keepConnected,
      });
    }

    const receiving = wifi.status?.receiving;
    if (receiving && (receiving.active > 0 || receiving.indexing)) {
      // Files arrive one by one and the phone does not say how many will follow, so there is no total.
      out.push({
        id: 'wifi',
        title: t.jobs.title.wifi,
        stage: receiving.active > 0 ? t.wifi.receiving : t.wifi.indexing,
        fraction: null,
        detail: t.wifi.receivedCount(receiving.stored),
        path: '/iphone',
      });
    }

    const bak = backup.status;
    if (bak?.running) {
      out.push({
        id: 'backup',
        title: t.jobs.title.backup,
        stage: t.backup.stage[bak.stage],
        fraction: bak.totalBytes > 0 ? ratio(bak.uploadedBytes, bak.totalBytes) : ratio(bak.uploaded, bak.total),
        detail: bak.total > 0 ? t.jobs.files(bak.uploaded, bak.total) : '',
        path: '/backup',
      });
    }

    const res = backup.restore;
    if (res?.running) {
      out.push({
        id: 'restore',
        title: t.jobs.title.restore,
        stage: t.backup.restoreRunning,
        fraction: res.totalBytes > 0 ? ratio(res.doneBytes, res.totalBytes) : ratio(res.done, res.total),
        detail: res.total > 0 ? t.backup.restoreProgress(res.done, res.total) : '',
        path: '/backup',
      });
    }

    const clean = cleanup.status;
    if (clean?.running && clean.tool) {
      const organize = clean.tool === 'organize';
      out.push({
        id: 'cleanup',
        title: organize ? t.cleanup.tool.organize : t.jobs.scanOf(t.cleanup.tool[clean.tool]),
        stage: t.cleanup.stage[clean.stage] ?? (clean.stage || t.cleanup.scanning),
        fraction: ratio(clean.done, clean.total),
        detail: clean.total > 0 ? t.cleanup.progress(clean.done, clean.total) : '',
        path: `/cleanup/${clean.tool}`,
        caution: organize ? t.cleanup.organize.keepDrive : undefined,
      });
    }

    return out;
  });

  /** Follows every job source from app start. Safe to call more than once. */
  init() {
    phone.watch();
    wifi.watch();
    backup.watch();
    void cleanup.init();
    $effect.root(() => {
      $effect(() => this.track(this.list));
    });
  }

  /** Rate-based estimate per job and stage; restarts whenever a job changes stage or goes backwards. */
  private track(list: Job[]) {
    const now = Date.now();
    const next: Partial<Record<JobId, number>> = {};
    for (const id of [...this.samples.keys()]) {
      if (!list.some((j) => j.id === id)) this.samples.delete(id);
    }
    for (const job of list) {
      if (job.fraction == null) {
        this.samples.delete(job.id);
        continue;
      }
      const key = `${job.title}|${job.stage}`;
      const start = this.samples.get(job.id);
      if (!start || start.key !== key || job.fraction < start.fraction) {
        this.samples.set(job.id, { key, at: now, fraction: job.fraction });
        continue;
      }
      const elapsed = now - start.at;
      const progressed = job.fraction - start.fraction;
      if (elapsed >= ETA_MIN_ELAPSED_MS && progressed >= ETA_MIN_PROGRESS && job.fraction < 1) {
        next[job.id] = ((1 - job.fraction) * elapsed) / progressed / 1000;
      }
    }
    this.eta = next;
  }

  /** "còn khoảng 12 phút" for a job, or "" while unknown. */
  etaText(id: JobId): string {
    const seconds = this.eta[id];
    return seconds == null ? '' : formatEta(seconds);
  }
}

export function formatEta(seconds: number): string {
  if (seconds < 60) return t.jobs.etaUnderMinute;
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return t.jobs.etaMinutes(minutes);
  const hours = Math.floor(minutes / 60);
  return t.jobs.etaHours(hours, Math.round((minutes % 60) / 5) * 5);
}

export const jobs = new Jobs();
