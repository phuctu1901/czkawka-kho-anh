# Sao lưu ảnh từ iPhone về Mac qua Wi-Fi bằng app Immich

Kho Ảnh có một máy chủ nhỏ "nói chuyện" được với app **Immich** chính thức trên iPhone (cũng dùng được với
Android). Bạn cài app Immich, trỏ nó về máy Mac, và ảnh, video, Live Photo sẽ tự chép về thư viện Kho Ảnh mà
không cần cắm cáp.

Máy chủ này chỉ **nhận ảnh**. Nó không phải Immich đầy đủ: bạn không xem được thư viện trên điện thoại (xem mục
"Những thứ không hoạt động").

> Tính năng đang ở giai đoạn đầu và **chưa được thử với iPhone thật**. Lần đầu dùng, hãy thử với vài ảnh, kiểm tra
> trên Mac rồi mới bật sao lưu toàn bộ. Tên nút trong app Immich có thể khác đôi chút tùy phiên bản.

## Cần có

- Mac đang mở Kho Ảnh, đã bật máy chủ sao lưu Wi-Fi và đã đặt **e-mail + mật khẩu** (ít nhất 8 ký tự). Đây là tài
  khoản riêng của máy chủ này, không liên quan Apple ID hay tài khoản nào khác.
- iPhone và Mac cùng mạng Wi-Fi (hoặc cùng Tailscale, xem bên dưới).
- App **Immich** trên App Store, bản **4.x** (máy chủ đang giả lập Immich 4.0.1).
- Ổ chứa thư viện còn trống trên 256 MB; thấp hơn mức này máy chủ từ chối nhận.

## Kết nối

1. Trong Kho Ảnh, mở trang **iPhone**, phần "Qua Wi-Fi bằng app Immich": bấm "Đặt tài khoản…" để đặt e-mail và
   mật khẩu, rồi bật "Nhận ảnh qua Wi-Fi". Trang này hiện sẵn địa chỉ cần gõ (có nút Sao chép), ví dụ
   `http://192.168.1.20:2283`; các địa chỉ khác của máy (tên `.local`, Tailscale) nằm ngay bên dưới.
2. Mở Immich trên iPhone. Ở ô địa chỉ máy chủ, gõ đầy đủ:

   ```text
   http://192.168.1.20:2283
   ```

   **Phải có `http://` ở đầu.** Nếu bỏ, app tự thêm `https://` và sẽ không kết nối được.
3. iPhone hỏi quyền tìm thiết bị trong mạng nội bộ (Local Network): chọn cho phép. Nếu macOS hỏi có cho Kho Ảnh
   nhận kết nối đến không: chọn Allow.
4. Đăng nhập bằng e-mail và mật khẩu đã đặt trên Mac.
5. Khi app xin quyền truy cập Ảnh, chọn **toàn bộ ảnh** (Full Access). Nếu chỉ cho một phần, app chỉ sao lưu phần
   đó.

## Bật sao lưu

1. Trong Immich, mở trang sao lưu (biểu tượng đám mây ở góc trên).
2. Chọn album cần sao lưu. Chọn **Recents** nếu muốn sao lưu tất cả.
3. Bật sao lưu. App sẽ băm (hash) ảnh trên máy trước, lần đầu có thể mất vài phút với thư viện lớn, rồi bắt đầu
   tải lên. Giữ app mở và màn hình sáng trong lần sao lưu đầu để nhanh nhất.
4. Muốn tự động: bật sao lưu nền (background backup) trong phần cài đặt sao lưu của app. iOS tự quyết định lúc
   chạy nền (thường khi đang sạc và có Wi-Fi), nên không tức thì. Mac phải đang bật và Kho Ảnh đang chạy.

Ảnh đã về Mac sẽ hiện dấu "đã sao lưu" trong app. Lần sau app chỉ gửi ảnh mới.

## Ảnh nằm ở đâu trên Mac

- Trong thư viện Kho Ảnh, theo thư mục `Năm/Tháng` của ngày chụp, ví dụ `2024/03/IMG_0001.HEIC`. Ảnh không rõ
  ngày vào thư mục `undated`.
- Giữ nguyên tên gốc. Trùng tên nhưng khác nội dung thì thêm số, ví dụ `IMG_0001 (1).HEIC`. Không bao giờ ghi đè
  tệp có sẵn.
- Live Photo gồm hai tệp nằm cạnh nhau, cùng tên: `IMG_0001.HEIC` và `IMG_0001.MOV`.
- Ảnh đã có trong lần tải trước sẽ không tải lại và không tạo tệp thứ hai.
- Ảnh đã có sẵn trong thư viện (ví dụ từng nhập qua cáp) được nhận ra theo nội dung và không chép thêm bản thứ hai.
- Mỗi đợt sao lưu được ghi như một lần nhập trong "Các lần nhập trước" của trang iPhone, có thể gỡ giống nhập
  qua cáp; điện thoại sẽ gửi lại các ảnh đó ở lần sao lưu sau.
- Khi đang sắp xếp thư mục ảnh, máy Mac tạm từ chối nhận; app sẽ thử lại sau.

## Dùng ngoài mạng nhà: Tailscale

Máy chủ dùng HTTP thường, **không mã hóa**. Trong mạng Wi-Fi nhà thì ổn. Ra ngoài, đừng mở cổng 2283 ra Internet;
hãy dùng Tailscale:

1. Cài Tailscale trên Mac và iPhone, đăng nhập cùng một tài khoản.
2. Trong Immich, dùng địa chỉ Tailscale của Mac thay cho IP Wi-Fi, ví dụ `http://100.101.102.103:2283` hoặc
   `http://ten-may-mac:2283` (tên MagicDNS). Vẫn là `http://`; Tailscale đã mã hóa đường truyền.
3. Dùng địa chỉ Tailscale cả khi ở nhà cũng được, khỏi phải đổi địa chỉ.

## Những thứ không hoạt động

- **Xem thư viện trên điện thoại.** Dòng thời gian trong app chỉ có ảnh trên chính iPhone. Ảnh đã nằm trên Mac
  không có ảnh thu nhỏ và không tải về xem được. Hãy xem trong Kho Ảnh trên Mac.
- Tìm kiếm, bản đồ, nhận diện người, kỷ niệm, chia sẻ, đối tác, thùng rác, thẻ, thư mục khóa: đều trống.
- **Xóa từ điện thoại không xóa trên Mac.** Máy chủ từ chối mọi lệnh xóa.
- Album tạo từ app chỉ được ghi nhớ để app khỏi tạo lại; chúng không thành thư mục trên Mac.
- Chỉ có một tài khoản. Không có đăng nhập OAuth, passkey, mã PIN.
- Bản web của Immich không có ở địa chỉ này.

## Lưu ý quan trọng

- Tính năng **giải phóng dung lượng** (xóa ảnh trên iPhone sau khi sao lưu) của Immich sẽ xóa ảnh khỏi điện
  thoại. Khi đó Mac giữ bản duy nhất. Chỉ dùng sau khi đã kiểm tra ảnh trên Mac và Mac có sao lưu riêng.
- Nếu ổ chứa thư viện bị rút, máy chủ từ chối nhận ảnh cho đến khi cắm lại; app sẽ thử lại sau.
- Nếu bạn xóa hoặc hoàn tác ảnh trên Mac, điện thoại sẽ coi các ảnh đó là chưa sao lưu và gửi lại ở lần sau.

## Khi gặp trục trặc

| Hiện tượng | Cách xử lý |
| --- | --- |
| Không kết nối được máy chủ | Kiểm tra đã gõ `http://`, đúng IP, cổng `2283`; hai máy cùng Wi-Fi; Kho Ảnh đang mở và máy chủ đang bật; đã cho phép Local Network trên iPhone (Settings > Privacy & Security > Local Network > Immich). |
| Sai e-mail hoặc mật khẩu | Đặt lại mật khẩu trong Kho Ảnh trên Mac. Sai quá 5 lần sẽ bị khóa đăng nhập 5 phút. |
| IP của Mac đổi sau khi khởi động lại router | Đặt IP cố định cho Mac trong router, hoặc dùng địa chỉ Tailscale. |
| App báo hết dung lượng (quota) | Ổ chứa thư viện gần đầy; dọn bớt rồi sao lưu lại. |
| App báo phiên bản máy chủ không tương thích sau khi cập nhật Immich | App Immich đã lên bản lớn mới; cần cập nhật Kho Ảnh. Tạm thời đừng cập nhật app Immich nếu sao lưu đang chạy tốt. |
| Sao lưu nền không chạy | Mở app một lúc khi đang sạc và có Wi-Fi; bật Background App Refresh cho Immich; tắt Low Power Mode. |
| Mất hoặc bán điện thoại | Trong Kho Ảnh, thu hồi thiết bị đó trong danh sách thiết bị đã đăng nhập và đổi mật khẩu. |
