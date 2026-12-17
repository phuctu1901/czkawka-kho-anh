export type ThemePref = 'system' | 'light' | 'dark';

const KEY = 'kho-anh.theme';

class Theme {
  pref = $state<ThemePref>('system');
  systemDark = $state(false);
  dark = $derived(this.pref === 'dark' || (this.pref === 'system' && this.systemDark));

  init() {
    const stored = localStorage.getItem(KEY);
    if (stored === 'light' || stored === 'dark' || stored === 'system') this.pref = stored;
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    this.systemDark = mq.matches;
    mq.addEventListener('change', (e) => (this.systemDark = e.matches));
    $effect.root(() => {
      $effect(() => {
        document.documentElement.classList.toggle('dark', this.dark);
        document.documentElement.style.colorScheme = this.dark ? 'dark' : 'light';
      });
    });
  }

  set(pref: ThemePref) {
    this.pref = pref;
    localStorage.setItem(KEY, pref);
  }

  /** Top-bar toggle: flips the effective theme and pins it. */
  toggle() {
    this.set(this.dark ? 'light' : 'dark');
  }
}

export const theme = new Theme();
