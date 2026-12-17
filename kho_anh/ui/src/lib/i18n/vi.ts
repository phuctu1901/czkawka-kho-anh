// Vietnamese UI strings. Add another dictionary with the same shape (`Dict`) to support more languages.

export const vi = {
  locale: 'vi-VN',
  appName: 'Kho Ảnh',

  nav: {
    photos: 'Ảnh',
    explore: 'Khám phá',
    map: 'Bản đồ',
    people: 'Mọi người',
    favorites: 'Yêu thích',
    albums: 'Album',
    trash: 'Thùng rác',
    settings: 'Cài đặt',
    library: 'Thư viện',
  },

  common: {
    cancel: 'Huỷ',
    close: 'Đóng',
    save: 'Lưu',
    create: 'Tạo',
    delete: 'Xoá',
    rename: 'Đổi tên',
    confirm: 'Xác nhận',
    loading: 'Đang tải…',
    retry: 'Thử lại',
    back: 'Quay lại',
    unknown: 'Không rõ',
    photos: (n: number) => `${n.toLocaleString('vi-VN')} ảnh`,
    items: (n: number) => `${n.toLocaleString('vi-VN')} mục`,
  },

  topbar: {
    searchPlaceholder: 'Tìm ảnh của bạn',
    themeToggle: 'Đổi giao diện sáng/tối',
    clearSearch: 'Xoá tìm kiếm',
  },

  theme: {
    label: 'Giao diện',
    system: 'Theo hệ thống',
    light: 'Sáng',
    dark: 'Tối',
  },

  timeline: {
    undated: 'Không rõ ngày',
    empty: 'Chưa có ảnh nào',
    emptyHint: 'Thêm thư mục ảnh trong Cài đặt rồi bấm "Quét thư viện".',
    selectDay: 'Chọn cả ngày',
    deselectDay: 'Bỏ chọn cả ngày',
    loadError: 'Không tải được dòng thời gian',
  },

  tile: {
    select: 'Chọn',
    favorite: 'Yêu thích',
    livePhoto: 'Ảnh động (Live Photo)',
    broken: 'Không đọc được tệp',
    offline: 'Ngoại tuyến — không tìm thấy tệp',
    video: 'Video',
  },

  selection: {
    count: (n: number) => `Đã chọn ${n.toLocaleString('vi-VN')}`,
    clear: 'Bỏ chọn',
    favorite: 'Yêu thích',
    unfavorite: 'Bỏ yêu thích',
    addToAlbum: 'Thêm vào album',
    trash: 'Xoá',
    restore: 'Khôi phục',
    deleteForever: 'Xoá khỏi thư viện',
    removeFromAlbum: 'Gỡ khỏi album',
    selectAll: 'Chọn tất cả',
  },

  toast: {
    favorited: (n: number) => `Đã thêm ${n} mục vào Yêu thích`,
    unfavorited: (n: number) => `Đã bỏ ${n} mục khỏi Yêu thích`,
    trashed: (n: number) => `Đã chuyển ${n} mục vào Thùng rác`,
    restored: (n: number) => `Đã khôi phục ${n} mục`,
    addedToAlbum: (n: number, album: string) => `Đã thêm ${n} mục vào "${album}"`,
    removedFromAlbum: (n: number) => `Đã gỡ ${n} mục khỏi album`,
    emptied: (n: number) => `Đã chuyển ${n} tệp vào Thùng rác của macOS`,
    emptyErrors: (n: number) => `${n} tệp không chuyển được`,
    rootsSaved: 'Đã lưu thư mục thư viện, đang quét…',
    error: 'Có lỗi xảy ra',
  },

  albumPicker: {
    title: 'Thêm vào album',
    newAlbum: 'Album mới',
    newAlbumPlaceholder: 'Tên album',
    empty: 'Chưa có album nào',
  },

  albums: {
    title: 'Album',
    create: 'Tạo album',
    createTitle: 'Album mới',
    namePlaceholder: 'Tên album',
    untitled: 'Album không tên',
    empty: 'Chưa có album nào',
    emptyHint: 'Chọn ảnh trong dòng thời gian rồi bấm "Thêm vào album", hoặc tạo album mới.',
    deleteTitle: 'Xoá album?',
    deleteBody: (name: string) =>
      `Album "${name}" sẽ bị xoá. Ảnh trong album vẫn còn nguyên trong thư viện.`,
    updated: (d: string) => `Cập nhật ${d}`,
    notFound: 'Không tìm thấy album',
    emptyAlbum: 'Album này chưa có ảnh',
  },

  favorites: {
    title: 'Yêu thích',
    empty: 'Chưa có ảnh yêu thích',
    emptyHint: 'Bấm biểu tượng trái tim khi xem ảnh để thêm vào đây.',
  },

  trash: {
    title: 'Thùng rác',
    empty: 'Thùng rác trống',
    emptyHint: 'Ảnh đã xoá sẽ nằm ở đây cho đến khi bạn dọn sạch thùng rác.',
    info: 'Ảnh trong Thùng rác chỉ bị ẩn khỏi thư viện. Tệp gốc vẫn nằm nguyên trên ổ đĩa.',
    restoreAll: 'Khôi phục tất cả',
    emptyAll: 'Dọn sạch thùng rác',
    confirmTitle: 'Dọn sạch thùng rác?',
    confirmBody: (n: number) =>
      `${n.toLocaleString('vi-VN')} tệp sẽ được chuyển vào Thùng rác của macOS và gỡ khỏi Kho Ảnh. ` +
      'Bạn vẫn lấy lại được trong Thùng rác của macOS cho đến khi dọn Thùng rác ở đó.',
    confirmSelectedTitle: 'Xoá khỏi thư viện?',
    confirmButton: 'Chuyển vào Thùng rác macOS',
  },

  people: {
    title: 'Mọi người',
    empty: 'Chưa nhận diện được khuôn mặt nào',
    emptyHint: 'Bật AI trong Cài đặt để gom ảnh theo khuôn mặt.',
    unnamed: 'Thêm tên',
    namePlaceholder: 'Nhập tên',
    hide: 'Ẩn người này',
    unhide: 'Hiện người này',
    showHidden: 'Hiện người đã ẩn',
    hiddenBadge: 'Đã ẩn',
    merge: 'Gộp người',
    mergeHint: 'Chọn từ hai người trở lên rồi bấm Gộp. Người được chọn đầu tiên sẽ được giữ lại.',
    mergeAction: (n: number) => `Gộp ${n} người`,
    mergeConfirmTitle: 'Gộp những người này?',
    mergeConfirmBody: (target: string, n: number) =>
      `${n} người sẽ được gộp vào "${target}". Không thể hoàn tác.`,
    faces: (n: number) => `${n.toLocaleString('vi-VN')} ảnh`,
    notFound: 'Không tìm thấy người này',
  },

  map: {
    title: 'Bản đồ',
    empty: 'Chưa có ảnh nào có vị trí GPS',
    selected: (n: number) => `${n.toLocaleString('vi-VN')} ảnh tại đây`,
    attribution: '© Những người đóng góp OpenStreetMap',
  },

  explore: {
    title: 'Khám phá',
    people: 'Mọi người',
    seeAll: 'Xem tất cả',
    places: 'Địa điểm',
    openMap: 'Mở bản đồ',
    searchTitle: 'Tìm kiếm',
    aiHint: "Tìm bằng câu mô tả như 'bãi biển lúc hoàng hôn' sau khi bật AI trong Cài đặt",
    results: (n: number, q: string) => `${n.toLocaleString('vi-VN')} kết quả cho "${q}"`,
    noResults: (q: string) => `Không tìm thấy ảnh nào cho "${q}"`,
    prompt: 'Nhập từ khoá để tìm: tên tệp, máy ảnh, ngày tháng hoặc mô tả.',
  },

  memories: {
    title: 'Ngày này năm xưa',
    yearsAgo: (n: number) => (n === 1 ? '1 năm trước' : `${n} năm trước`),
    pause: 'Tạm dừng',
    play: 'Phát',
    previous: 'Trước',
    next: 'Tiếp',
    openPhoto: 'Mở ảnh',
  },

  viewer: {
    close: 'Đóng',
    previous: 'Ảnh trước',
    next: 'Ảnh tiếp',
    favorite: 'Yêu thích',
    unfavorite: 'Bỏ yêu thích',
    trash: 'Xoá',
    restore: 'Khôi phục',
    addToAlbum: 'Thêm vào album',
    info: 'Thông tin',
    reveal: 'Hiện trong Finder',
    playLive: 'Phát Live Photo',
    stopLive: 'Dừng Live Photo',
    zoomIn: 'Phóng to',
    zoomOut: 'Thu nhỏ',
    broken: 'Không đọc được tệp này',
    offline: 'Tệp đang ngoại tuyến (ổ đĩa chưa cắm hoặc tệp đã bị di chuyển)',
    loadError: 'Không tải được ảnh',
  },

  info: {
    title: 'Thông tin',
    details: 'Chi tiết',
    dateSource: {
      exif: 'Ngày từ EXIF',
      fileName: 'Ngày từ tên tệp',
      folderName: 'Ngày từ tên thư mục',
      modificationTime: 'Ngày sửa tệp',
    },
    noDate: 'Không rõ ngày chụp',
    people: 'Mọi người',
    albums: 'Album',
    location: 'Vị trí',
    path: 'Đường dẫn',
    camera: 'Máy ảnh',
    lens: 'Ống kính',
    trashedAt: (d: string) => `Đã xoá lúc ${d}`,
    megapixels: (mp: string) => `${mp} MP`,
  },

  settings: {
    title: 'Cài đặt',
    library: 'Thư viện',
    libraryHint: 'Kho Ảnh chỉ đọc các thư mục này, không bao giờ sửa hay di chuyển ảnh của bạn.',
    addFolder: 'Thêm thư mục',
    pastePath: 'Hoặc dán đường dẫn thư mục',
    pathPlaceholder: '/Volumes/…/Ảnh',
    add: 'Thêm',
    remove: 'Gỡ',
    noRoots: 'Chưa có thư mục nào',
    saveAndScan: 'Lưu và quét',
    scan: 'Quét thư viện',
    scanning: 'Đang quét…',
    assets: (n: number) => `${n.toLocaleString('vi-VN')} tệp trong thư viện`,
    lastIndexed: (d: string) => `Lần quét gần nhất: ${d}`,
    neverIndexed: 'Chưa quét lần nào',
    stage: {
      idle: 'Đang chờ',
      scanning: 'Đang tìm tệp',
      reading: 'Đang đọc thông tin ảnh',
      thumbnails: 'Đang tạo ảnh thu nhỏ',
      faces: 'Đang nhận diện khuôn mặt',
      clip: 'Đang phân tích nội dung ảnh',
    },
    ai: 'Trí tuệ nhân tạo (chạy trên máy)',
    aiHint:
      'Nhận diện khuôn mặt và tìm ảnh bằng câu mô tả. Mô hình được tải về một lần, ảnh không bao giờ rời khỏi máy.',
    aiReady: 'Mô hình đã sẵn sàng',
    aiNotReady: 'Chưa tải mô hình',
    aiStart: 'Bật AI',
    aiRun: 'Phân tích ảnh',
    aiRunning: 'Đang phân tích…',
    aiPreparing: 'Đang chuẩn bị mô hình AI (chỉ lần đầu, có thể mất vài phút)…',
    aiDownloading: (done: string, total: string) => `Đang tải mô hình: ${done} / ${total}`,
    aiClip: (done: number, total: number) => `Nội dung ảnh: ${done.toLocaleString('vi-VN')} / ${total.toLocaleString('vi-VN')}`,
    aiFaces: (done: number, total: number) => `Khuôn mặt: ${done.toLocaleString('vi-VN')} / ${total.toLocaleString('vi-VN')}`,
    appearance: 'Giao diện',
    dialogTitle: 'Chọn thư mục ảnh',
    pickerUnavailable: 'Không mở được hộp chọn thư mục. Hãy dán đường dẫn vào ô bên dưới.',
  },

  welcome: {
    title: 'Chào mừng đến với Kho Ảnh',
    body: 'Chọn thư mục chứa ảnh của bạn. Kho Ảnh sẽ lập chỉ mục để xem nhanh, không sửa hay di chuyển tệp nào.',
    choose: 'Chọn thư mục ảnh',
    orPaste: 'hoặc dán đường dẫn',
    start: 'Bắt đầu',
  },

  date: {
    /** e.g. "Tháng 4, 2025" */
    month: (month: number, year: number) => `Tháng ${month}, ${year}`,
    monthShort: (month: number) => `Th${month}`,
  },

  units: {
    bytes: ['B', 'KB', 'MB', 'GB', 'TB'],
  },
};

export type Dict = typeof vi;
