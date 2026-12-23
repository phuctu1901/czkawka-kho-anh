// Dev-only synthetic backend for the Wi-Fi backup section of the iPhone page (see fixture.ts). Generated data only.
//
// Pick a starting state with `wifi=` next to `?fixture`:
//   off (default: never set up) | noaccount (turned on, no account) | on (running, two phones)
//   | receiving (a phone is uploading) | portinuse | offline (destination drive unplugged) | local (this Mac only)
import { emit } from '@tauri-apps/api/event';
import type { WifiSettings, WifiStatus } from '../lib/types';

type Args = Record<string, unknown>;

const scenario = new URLSearchParams(location.search).get('wifi') ?? 'off';
const setUp = scenario !== 'off' && scenario !== 'noaccount';
const TICK_MS = 700;
const PORT_ERROR =
  'Cổng 2283 đang được ứng dụng khác dùng (Immich, hoặc một Kho Ảnh khác đang mở?). Hãy đổi sang cổng khác hoặc tắt ứng dụng đó rồi bật lại.';

function addresses(port: number, allInterfaces: boolean): string[] {
  return allInterfaces
    ? [`http://192.168.1.20:${port}`, `http://100.101.102.103:${port}`, `http://MacBook-Pro-cua-Minh.local:${port}`]
    : [`http://127.0.0.1:${port}`];
}

let status: WifiStatus = {
  enabled: scenario !== 'off',
  running: setUp && scenario !== 'portinuse',
  port: 2283,
  allInterfaces: scenario !== 'local',
  destination: null,
  destinationPath: '/Volumes/FIXTURE_SSD/photos',
  addresses: addresses(2283, scenario !== 'local'),
  ownerEmail: setUp ? 'minh@example.com' : null,
  devices: setUp
    ? [
        {
          id: 'fixture-session-1',
          name: 'iPhone15,2 (Immich)',
          appVersion: '4.0.1',
          createdAt: '2026-12-20T12:00:00Z',
          lastSeenAt: '2026-12-23T00:10:00Z',
          online: scenario === 'receiving',
        },
        {
          id: 'fixture-session-2',
          name: 'iPad13,4 (Immich)',
          appVersion: '4.0.0',
          createdAt: '2026-12-21T09:30:00Z',
          lastSeenAt: '2026-12-21T09:42:00Z',
          online: false,
        },
      ]
    : [],
  lastUpload: setUp
    ? { at: '2026-12-22T14:31:00Z', fileName: 'IMG_8412.HEIC', deviceName: 'iPhone15,2 (Immich)' }
    : null,
  receiving: {
    active: 0,
    fileName: null,
    receivedBytes: 0,
    expectedBytes: 0,
    stored: 0,
    duplicates: 0,
    failed: 0,
    indexing: false,
  },
  error: scenario === 'portinuse' ? PORT_ERROR : null,
  notice:
    scenario === 'offline'
      ? 'Không truy cập được thư mục nhận ảnh (ổ đĩa chưa được cắm?). Điện thoại sẽ tự thử lại ở lần sao lưu sau.'
      : null,
};

function publish(next: WifiStatus): WifiStatus {
  status = next;
  void emit('wifi-status', status);
  return status;
}

if (scenario === 'receiving') {
  status.receiving = { ...status.receiving, active: 1, fileName: 'IMG_8440.MOV', stored: 27, duplicates: 3 };
  setInterval(() => {
    const stored = status.receiving.stored + 1;
    publish({
      ...status,
      receiving: { ...status.receiving, stored, fileName: `IMG_${8413 + stored}.HEIC`, indexing: stored % 5 === 0 },
    });
  }, TICK_MS);
}

export const wifiHandlers: Record<string, (a: Args) => unknown> = {
  wifi_status: () => status,
  wifi_set_settings: ({ settings }) => {
    const s = settings as WifiSettings;
    if (s.port === 8080) return publish({ ...status, ...s, running: false, error: PORT_ERROR.replace('2283', '8080') });
    return publish({
      ...status,
      ...s,
      running: s.enabled && !!status.ownerEmail,
      error: null,
      addresses: addresses(s.port, s.allInterfaces),
      destinationPath: s.destination ?? '/Volumes/FIXTURE_SSD/photos',
    });
  },
  wifi_set_owner: ({ email, password }) => {
    if ((password as string).length < 8) throw 'Mật khẩu cần ít nhất 8 ký tự';
    return publish({ ...status, ownerEmail: email as string, running: status.enabled, error: null });
  },
  wifi_revoke_device: ({ id }) => publish({ ...status, devices: status.devices.filter((d) => d.id !== id) }),
  wifi_revoke_all: () => publish({ ...status, devices: [] }),
};
