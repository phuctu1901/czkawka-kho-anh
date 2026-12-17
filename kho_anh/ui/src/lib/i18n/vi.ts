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
    iphone: 'iPhone',
    backup: 'Sao lưu',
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
    backupState: {
      none: 'Chưa sao lưu',
      pending: 'Chờ sao lưu',
      uploaded: 'Đã sao lưu',
      failed: 'Sao lưu lỗi',
    },
  },

  phone: {
    title: 'Nhập từ iPhone',
    loadError: 'Không đọc được danh sách thiết bị',
    noDevice: 'Chưa thấy iPhone nào',
    noDeviceSteps: [
      'Cắm iPhone vào máy Mac bằng cáp',
      'Mở khoá iPhone',
      'Bấm "Tin cậy" khi iPhone hỏi "Tin cậy máy tính này?"',
    ],
    noDeviceHint: 'Kho Ảnh tự nhận ra iPhone ngay khi cắm vào, không cần bấm gì thêm.',
    chooseDevice: 'Chọn thiết bị',
    locked: 'iPhone đang khoá',
    lockedHint:
      'Mở khoá iPhone bằng Face ID hoặc mật mã và giữ màn hình sáng. Kho Ảnh sẽ tự đọc tiếp ngay sau đó.',
    notReady: 'Đang chờ iPhone cho phép',
    notReadyHint:
      'Nếu iPhone hỏi "Tin cậy máy tính này?", hãy bấm Tin cậy rồi nhập mật mã. ' +
      'Với thư viện lớn, đọc danh sách ảnh có thể mất vài phút.',
    onDevice: (n: number) => `${n.toLocaleString('vi-VN')} ảnh và video trên máy`,
    planning: 'Đang so với thư viện để tìm ảnh mới…',
    planError: 'Không đọc được ảnh trên iPhone',
    newItems: (n: number, size: string) => `${n.toLocaleString('vi-VN')} ảnh và video mới (${size})`,
    nothingNew: 'Không có ảnh mới',
    nothingNewHint: 'Mọi ảnh và video trên iPhone này đã có trong thư viện.',
    alreadyInLibrary: (n: number) => `${n.toLocaleString('vi-VN')} đã có trong thư viện`,
    destination: 'Chép vào',
    changeDestination: 'Đổi thư mục',
    useDefault: 'Về mặc định',
    destinationDialog: 'Chọn thư mục để chép ảnh từ iPhone',
    free: (size: string) => `Còn trống ${size}`,
    spaceTight: (need: string, free: string) =>
      `Lần nhập này cần ${need}, ổ đích chỉ còn ${free}. Nhập xong ổ sẽ gần đầy.`,
    spaceShort: (need: string, free: string) =>
      `Không đủ chỗ: cần ${need} nhưng ổ đích chỉ còn ${free}. Hãy đổi sang thư mục trên ổ khác hoặc dọn bớt ổ này.`,
    importButton: (n: number) => `Nhập ${n.toLocaleString('vi-VN')} mục`,
    neverDeletes: 'Kho Ảnh không bao giờ xoá hay sửa ảnh trên iPhone.',
    stage: {
      idle: 'Đang chờ',
      listing: 'Đang đọc danh sách ảnh trên iPhone',
      copying: 'Đang chép ảnh',
      verifying: 'Đang kiểm tra bản chép',
      indexing: 'Đang thêm vào thư viện',
    },
    progress: (done: number, total: number) =>
      `${done.toLocaleString('vi-VN')} / ${total.toLocaleString('vi-VN')} mục`,
    keepConnected: 'Giữ iPhone cắm cáp và mở khoá cho đến khi nhập xong.',
    cancel: 'Dừng nhập',
    cancelling: 'Đang dừng…',
    doneTitle: 'Nhập xong',
    doneWithErrors: 'Nhập xong, có mục bị lỗi',
    stoppedTitle: 'Lần nhập đã dừng giữa chừng',
    processed: (done: number, total: number, size: string) =>
      `Đã xử lý ${done.toLocaleString('vi-VN')} / ${total.toLocaleString('vi-VN')} mục (${size}).`,
    errorCount: (n: number) => `${n.toLocaleString('vi-VN')} mục bị lỗi`,
    viewImported: 'Xem ảnh vừa nhập',
    dismiss: 'Xong',
    history: 'Các lần nhập trước',
    historyEmpty: 'Chưa có lần nhập nào.',
    historyItem: (n: number, size: string) => `${n.toLocaleString('vi-VN')} tệp · ${size}`,
    undo: 'Hoàn tác',
    undone: 'Đã hoàn tác',
    undoTitle: 'Hoàn tác lần nhập này?',
    undoBody: (n: number, device: string, date: string) =>
      `${n.toLocaleString('vi-VN')} tệp đã nhập từ "${device}" lúc ${date} sẽ được chuyển vào Thùng rác của macOS ` +
      'và gỡ khỏi Kho Ảnh. Ảnh trên iPhone không bị đụng tới. ' +
      'Bạn vẫn lấy lại được tệp trong Thùng rác của macOS cho đến khi dọn Thùng rác ở đó.',
    undoDone: (n: number) => `Đã chuyển ${n.toLocaleString('vi-VN')} tệp vào Thùng rác của macOS`,
  },

  backup: {
    title: 'Sao lưu lên Google Drive',
    intro:
      'Ảnh được mã hoá ngay trên máy Mac rồi mới tải lên. Google chỉ thấy dữ liệu đã mã hoá, kể cả tên tệp.',
    loadError: 'Không đọc được trạng thái sao lưu',
    change: 'Đổi',
    done: 'Xong',

    clientTitle: 'Kết nối Google của riêng bạn',
    clientBody:
      'Google yêu cầu mỗi ứng dụng có một "OAuth client". Bạn tự tạo client trong Google Cloud của mình ' +
      'để việc sao lưu không phụ thuộc bên thứ ba. Kho Ảnh chỉ xin quyền thấy những tệp do chính nó tạo ra trên Drive.',
    clientSet: 'Đã lưu OAuth client. Client secret nằm trong Keychain của macOS.',
    clientId: 'Client ID',
    clientSecret: 'Client secret',
    clientSecretHint: 'Client secret được cất vào Keychain và không bao giờ hiện lại ở đây.',
    clientSave: 'Lưu',
    clientSaved: 'Đã lưu OAuth client',
    guideSummary: 'Hướng dẫn tạo OAuth client (khoảng 10 phút)',
    guideSteps: [
      'Mở console.cloud.google.com bằng tài khoản Google sẽ chứa bản sao lưu, tạo một dự án mới (New Project) rồi chọn dự án đó.',
      'Vào "APIs & Services" → "Library", tìm "Google Drive API" và bấm "Enable".',
      'Vào "Google Auth Platform" → "Branding", bấm "Get Started": điền tên ứng dụng và e-mail của bạn, chọn Audience "External", bấm "Create".',
      'Vào "Google Auth Platform" → "Data Access" → "Add or Remove Scopes": chỉ tick ".../auth/drive.file", bấm "Update" rồi "Save".',
      'Vào "Google Auth Platform" → "Audience", bấm "Publish app" để chuyển sang "In production". ' +
        'Nếu để ở "Testing", Google bắt đăng nhập lại sau mỗi 7 ngày.',
      'Vào "Google Auth Platform" → "Clients" → "Create Client", chọn loại "Desktop app". ' +
        'Chép ngay "Client ID" và "Client secret" (secret chỉ hiện đầy đủ một lần) rồi dán vào hai ô bên dưới.',
      'Cất Client ID và Client secret cùng chỗ với mã khôi phục: khôi phục trên máy Mac khác cần đúng OAuth client này ' +
        '(cùng dự án Google Cloud), nếu không Drive sẽ hiện như trống.',
    ],

    signInTitle: 'Đăng nhập Google',
    signInBody: 'Kho Ảnh mở trình duyệt để bạn đăng nhập và cho phép lưu tệp vào Google Drive.',
    signIn: 'Đăng nhập bằng Google',
    signingIn: 'Đang chờ bạn đăng nhập trong trình duyệt…',
    signedInAs: (email: string) => `Đã đăng nhập: ${email}`,
    signOut: 'Đăng xuất',
    signedOut: 'Đã đăng xuất khỏi Google',
    driveUsage: (used: string, limit: string) => `Drive đã dùng ${used} / ${limit}`,
    driveUnlimited: (used: string) => `Drive đã dùng ${used}`,

    keyTitle: 'Khoá mã hoá',
    keyBody:
      'Khoá được sinh ngẫu nhiên và cất trong Keychain của máy Mac này. ' +
      'Khi tạo khoá, bạn nhận một mã khôi phục để giải mã bản sao lưu trên máy khác.',
    keySet: 'Khoá mã hoá đang nằm trong Keychain của máy Mac này.',
    createKey: 'Tạo khoá mã hoá',
    haveCode: 'Tôi đã có mã khôi phục',
    importHint: 'Dán mã khôi phục bạn đã cất khi tạo khoá lần trước.',
    importPlaceholder: 'Mã khôi phục',
    importKey: 'Dùng mã này',
    keyImported: 'Đã nhập khoá từ mã khôi phục',

    recoveryTitle: 'Mã khôi phục của bạn',
    recoveryOnce: 'Mã này chỉ hiện một lần duy nhất. Hãy cất nó ở nơi khác ngoài máy Mac này, ví dụ trình quản lý mật khẩu.',
    recoveryWarning:
      'Nếu mất cả Keychain của máy Mac này lẫn mã khôi phục, không ai giải mã được bản sao lưu nữa, ' +
      'kể cả Google và người làm ra Kho Ảnh.',
    recoveryCopy: 'Sao chép',
    recoveryCopied: 'Đã sao chép mã khôi phục',
    copyFailed: 'Không sao chép được. Hãy bôi đen mã rồi sao chép bằng tay.',
    recoveryAck: 'Tôi đã cất mã khôi phục ở nơi an toàn',

    dashboard: 'Tình trạng sao lưu',
    stage: {
      idle: 'Đang nghỉ',
      encrypting: 'Đang mã hoá',
      uploading: 'Đang tải lên',
      verifying: 'Đang kiểm tra bản đã tải',
      index: 'Đang tải chỉ mục lên',
    },
    allDone: 'Mọi tệp đã được sao lưu',
    summary: (uploaded: number, total: number) =>
      `Đã sao lưu ${uploaded.toLocaleString('vi-VN')} / ${total.toLocaleString('vi-VN')} tệp`,
    uploaded: 'Đã tải lên',
    pending: 'Đang chờ',
    failed: 'Lỗi',
    bytes: 'Dung lượng',
    bytesOf: (done: string, total: string) => `${done} / ${total}`,
    speed: 'Tốc độ',
    perSecond: (size: string) => `${size}/giây`,
    currentFile: 'Đang xử lý',
    lastBackup: (d: string) => `Lần sao lưu gần nhất: ${d}`,
    neverBackedUp: 'Chưa sao lưu lần nào',
    lastError: 'Lỗi gần nhất',
    start: 'Bắt đầu sao lưu',
    stop: 'Dừng',
    autoBackup: 'Tự động sao lưu',
    autoBackupHint: 'Tự tải ảnh mới lên khi thư viện có thay đổi.',
    limit: 'Giới hạn băng thông',
    limitHint: 'Để mạng không bị chậm khi đang sao lưu.',
    limitUnit: 'KB/giây',
    appendOnly: 'Sao lưu chỉ thêm, không tự xoá trên Drive. Xoá ảnh trong Kho Ảnh không xoá bản đã sao lưu.',
    quotaWarning: (need: string, free: string) =>
      `Còn ${need} cần tải lên nhưng Google Drive chỉ còn trống ${free}. Hãy nâng gói dung lượng trước khi sao lưu hết.`,
    folder: (name: string) => `Thư mục trên Drive: ${name}`,

    restore: 'Khôi phục từ Drive',
    restoreBody:
      'Tải toàn bộ bản sao lưu về và giải mã vào một thư mục bạn chọn. Thư viện hiện tại không bị thay đổi.',
    restoreTarget: 'Khôi phục vào',
    restoreNoTarget: 'Chưa chọn thư mục',
    restoreChoose: 'Chọn thư mục',
    restoreDialog: 'Chọn thư mục để khôi phục ảnh',
    restoreAll: 'Khôi phục toàn bộ',
    restoreRunning: 'Đang khôi phục',
    restoreStop: 'Dừng khôi phục',
    restoreProgress: (done: number, total: number) =>
      `${done.toLocaleString('vi-VN')} / ${total.toLocaleString('vi-VN')} tệp`,
    restoreDone: 'Khôi phục xong',
    restoreStopped: 'Khôi phục đã dừng giữa chừng',
    restoreErrors: (n: number) => `${n.toLocaleString('vi-VN')} tệp bị lỗi`,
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
