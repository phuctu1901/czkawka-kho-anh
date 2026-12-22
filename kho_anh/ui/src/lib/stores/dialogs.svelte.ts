export interface ConfirmOptions {
  title: string;
  body: string;
  confirmLabel?: string;
  danger?: boolean;
}

interface ConfirmRequest extends ConfirmOptions {
  resolve: (ok: boolean) => void;
}

interface AlbumPickRequest {
  resolve: (album: { id: number; name: string } | null) => void;
}

interface PromptRequest {
  title: string;
  placeholder: string;
  initial: string;
  confirmLabel: string;
  resolve: (value: string | null) => void;
}

class Dialogs {
  confirmReq = $state<ConfirmRequest | null>(null);
  albumReq = $state<AlbumPickRequest | null>(null);
  promptReq = $state<PromptRequest | null>(null);
  shortcutsOpen = $state(false);

  get anyOpen() {
    return !!(this.confirmReq || this.albumReq || this.promptReq || this.shortcutsOpen);
  }
}

export const dialogs = new Dialogs();

export function confirmDialog(opts: ConfirmOptions): Promise<boolean> {
  return new Promise((resolve) => {
    dialogs.confirmReq = {
      ...opts,
      resolve: (ok) => {
        dialogs.confirmReq = null;
        resolve(ok);
      },
    };
  });
}

export function pickAlbum(): Promise<{ id: number; name: string } | null> {
  return new Promise((resolve) => {
    dialogs.albumReq = {
      resolve: (a) => {
        dialogs.albumReq = null;
        resolve(a);
      },
    };
  });
}

export function promptDialog(opts: {
  title: string;
  placeholder: string;
  initial?: string;
  confirmLabel: string;
}): Promise<string | null> {
  return new Promise((resolve) => {
    dialogs.promptReq = {
      title: opts.title,
      placeholder: opts.placeholder,
      initial: opts.initial ?? '',
      confirmLabel: opts.confirmLabel,
      resolve: (v) => {
        dialogs.promptReq = null;
        resolve(v);
      },
    };
  });
}
