# Tạo OAuth client Google cho Kho Ảnh

Kho Ảnh cần một "OAuth client" đứng tên bạn để được phép ghi vào Google Drive của bạn. Làm một lần, khoảng 10 phút.
Tên menu dưới đây theo giao diện Google Cloud Console cuối năm 2026 ("Google Auth Platform"); Google hay đổi chữ,
nếu khác thì tìm mục có nghĩa tương đương.

## Các bước

1. Mở <https://console.cloud.google.com/>, đăng nhập bằng tài khoản Google sẽ chứa bản sao lưu.
2. Tạo dự án: bấm ô chọn dự án ở thanh trên cùng, chọn **New Project**, đặt tên ví dụ `Kho Anh`, bấm **Create**, rồi
   chọn dự án vừa tạo.
3. Bật Drive API: **Menu > APIs & Services > Library**, tìm `Google Drive API`, bấm **Enable**.
4. Khai báo màn hình xin quyền: **Menu > Google Auth Platform > Branding**, bấm **Get Started**.
   - **App name**: `Kho Anh`; **User support email**: e-mail của bạn.
   - **Audience**: chọn **External** (tài khoản Gmail thường không có lựa chọn Internal).
   - **Contact Information**: e-mail của bạn. Đồng ý điều khoản, bấm **Create**.
5. Khai báo quyền: **Google Auth Platform > Data Access > Add or Remove Scopes**, tick
   `https://www.googleapis.com/auth/drive.file`, bấm **Update** rồi **Save**. Không thêm quyền nào khác.
6. **Quan trọng, xem mục "Bẫy 7 ngày" bên dưới**: **Google Auth Platform > Audience**, ở **Publishing status** bấm
   **Publish app** để chuyển từ *Testing* sang *In production*.
7. Tạo client: **Google Auth Platform > Clients > Create Client**.
   - **Application type**: **Desktop app**; **Name**: `Kho Anh Mac`; bấm **Create**.
   - Hộp thoại hiện **Client ID** và **Client secret**. Chép cả hai ngay (hoặc bấm tải JSON): Google chỉ hiện đầy đủ
     client secret đúng một lần lúc tạo, sau đó chỉ còn 4 ký tự cuối.
8. Trong Kho Ảnh: Cài đặt > Sao lưu, dán Client ID và Client secret, bấm **Đăng nhập Google**. Trình duyệt mở trang
   xin quyền; chọn tài khoản và bấm cho phép. Xong thì quay lại app.
9. Cất Client ID, Client secret cùng chỗ với mã khôi phục (ví dụ SealKey). Lý do ở mục "Khôi phục trên máy mới".

## Bẫy 7 ngày

Nếu để **Publishing status** ở *Testing* (mặc định với loại External), Google cho refresh token hết hạn sau 7 ngày:
cứ một tuần Kho Ảnh lại báo "cần đăng nhập lại" và sao lưu dừng cho tới khi bạn đăng nhập. Tài liệu Google ghi rõ
dự án có màn hình xin quyền loại External ở trạng thái "Testing" được cấp refresh token hết hạn sau 7 ngày, trừ khi
chỉ xin quyền tên, e-mail, hồ sơ; quyền Drive không nằm trong ngoại lệ đó.

- Nguồn: <https://developers.google.com/identity/protocols/oauth2#expiration> và
  <https://support.google.com/cloud/answer/15549945> ("Authorizations by a test user will expire seven days from the
  time of consent").
- Cách tránh: làm bước 6 (**Publish app**). Quyền `drive.file` thuộc nhóm không nhạy cảm
  (<https://developers.google.com/workspace/drive/api/guides/api-specific-auth>); theo tài liệu, màn hình cảnh báo
  "app chưa xác minh" và giới hạn 100 người dùng chỉ áp dụng khi xin quyền nhạy cảm hoặc hạn chế. Điểm này mới đối
  chiếu với tài liệu, chưa thử trên tài khoản thật: nếu Google vẫn hiện cảnh báo, bấm **Advanced > Go to Kho Anh**.
- Nếu đã lỡ đăng nhập lúc còn *Testing*: sau khi bấm Publish app, vào Kho Ảnh đăng xuất rồi đăng nhập lại để lấy
  refresh token mới không hết hạn theo tuần.
- Nếu vẫn muốn để *Testing*: phải thêm e-mail của bạn vào **Audience > Test users**, và chấp nhận đăng nhập lại mỗi
  7 ngày.

## Những trường hợp khác khiến phải đăng nhập lại

Theo <https://developers.google.com/identity/protocols/oauth2#expiration>:

- bạn thu hồi quyền của app trong <https://myaccount.google.com/permissions>;
- refresh token không được dùng trong 6 tháng;
- một tài khoản có quá 100 refresh token cho cùng một client (đăng nhập lại rất nhiều lần), token cũ nhất bị huỷ.

Kho Ảnh báo "chưa đăng nhập Google" khi gặp các trường hợp này; đăng nhập lại là xong, dữ liệu trên Drive không ảnh
hưởng.

## Khôi phục trên máy mới

Cần ba thứ: tài khoản Google, **mã khôi phục**, và **OAuth client của cùng dự án Google Cloud** này.

- Quyền `drive.file` chỉ cho app thấy những tệp do chính client đó tạo. Client tạo trong một dự án khác sẽ thấy Drive
  trống và Kho Ảnh báo "không tìm thấy bản sao lưu". Vì vậy hãy giữ Client ID và Client secret; nếu mất secret, vào
  đúng dự án cũ, mở client và tạo secret mới (**Add secret**), đừng tạo dự án mới.
- Google tự xoá OAuth client không được dùng trong 6 tháng (có e-mail báo trước 30 ngày, khôi phục được trong khoảng
  30 ngày sau khi xoá). Kho Ảnh sao lưu thường xuyên thì client luôn được tính là đang dùng. Nguồn:
  <https://support.google.com/cloud/answer/15549257>.
- Đường lui không cần app và không cần client: mở <https://drive.google.com>, vào thư mục `Kho Anh Backup`, tải tệp
  về và giải mã bằng công cụ `age` (`brew install age`):

  ```sh
  # recovery.txt chứa đúng một dòng: mã khôi phục AGE-SECRET-KEY-1...
  age -d -i recovery.txt -o manifest.json manifests/manifest-000000000042.age   # chỉ mục: tên thật -> tệp trên Drive
  age -d -i recovery.txt -o anh.heic objects/ab/ab12...ef.age
  ```

  Trong `manifest.json`, mỗi mục `files` có `path` (tên thật) và `object.object_id` (tên tệp trên Drive, nằm trong
  thư mục con trùng 2 ký tự đầu).

## Giới hạn của Google nên biết

- Mỗi tài khoản tải lên tối đa 750 GB mỗi ngày; vượt thì bị chặn tải lên 24 giờ. Thư viện 136 GB không chạm mức này.
  Nguồn: <https://developers.google.com/workspace/drive/api/guides/limits>.
- Drive đầy thì Kho Ảnh dừng sao lưu và báo hết dung lượng; mua thêm dung lượng rồi chạy lại, phần đã tải không mất.
- Tệp bỏ vào thùng rác Drive vẫn tính dung lượng cho tới khi thùng rác được dọn (tự dọn sau 30 ngày).

## Chạy thử với Google thật

Sau khi có Client ID và secret, kiểm tra toàn bộ đường đi (đăng nhập, tải lên 5 MB, cắt giữa chừng rồi nối lại, sao
lưu và khôi phục) trong một thư mục thử riêng trên Drive:

```sh
KHO_ANH_GOOGLE_CLIENT_ID=... KHO_ANH_GOOGLE_CLIENT_SECRET=... \
  cargo run --release -p kho_anh_backup --example drive_smoke
```

Chương trình không in token hay khoá, không đụng tới Keychain và dữ liệu của app, và tự xoá thư mục thử khi xong.
