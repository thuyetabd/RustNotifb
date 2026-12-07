# RustInbox v0.3 — Báo chuông tin nhắn Fanpage bằng Cookie Facebook (Rust / Windows)

Ứng dụng Rust chạy nền nhẹ trên Windows: đăng nhập bằng file `cookies.json` xuất từ trình duyệt, kết nối trực tiếp tới WebSocket `/chat` (MQTT LightSpeed) của Meta Business Suite, phát tiếng chuông trên PC và hiển thị thông báo góc màn hình Windows khi có khách nhắn đến Fanpage.

## 1. Cách tạo file `rustinbox.exe`

### Cách A: Biên dịch trực tiếp trên Windows (1 click)
1. Cài Rust từ [https://rustup.rs](https://rustup.rs) (chọn mặc định MSVC).
2. Giải nén thư mục `rustinbox` và chạy file `build.bat` (hoặc mở PowerShell gõ `cargo build --release`).
3. Nhận file `target\release\rustinbox.exe`.

### Cách B: Không cần cài Rust trên máy (dùng GitHub Actions)
1. Đưa thư mục `rustinbox` lên một repository riêng tư (Private) trên GitHub.
2. Vào tab **Actions** -> chạy workflow **Build RustInbox Windows EXE**.
3. Sau khoảng 2 phút, tải về gói `rustinbox-windows-x64` chứa sẵn `rustinbox.exe`.

## 2. Cấu hình & Sử dụng

1. Đặt `rustinbox.exe` vào một thư mục riêng (ví dụ `C:\RustInbox\`).
2. Đổi tên `config.example.json` thành `config.json`. Điền `page_id` của Fanpage (số `asset_id` trên thanh địa chỉ Meta Business Suite) nếu bạn quản lý nhiều Page.
3. Trên trình duyệt đang mở `https://business.facebook.com/latest/inbox/all`, dùng tiện ích xuất cookie (như Cookie-Editor) ở định dạng **JSON** và lưu thành `cookies.json` cùng thư mục với `rustinbox.exe`.
4. Kiểm tra chuông & thông báo Windows trước:
   ```bat
   rustinbox.exe --test-bell
   ```
5. Chạy theo dõi trực tiếp (hiện log để kiểm tra kết nối):
   ```bat
   rustinbox.exe --debug
   ```
6. Khi đã ổn định, bật tự khởi động chạy ẩn cùng Windows:
   ```bat
   rustinbox.exe --install-autostart
   ```
   (Gỡ tự khởi động bằng `rustinbox.exe --remove-autostart`.)

## 3. Tùy chỉnh âm thanh & Kiểm tra khung Hex

- **Chuông tùy chỉnh:** đặt file âm thanh `.wav` vào cùng thư mục và điền tên file vào `"bell_wav_path"` trong `config.json` (ví dụ `"bell.wav"`). Nếu để `null`, ứng dụng phát tiếng chuông 2 nốt tích hợp sẵn.
- **Kiểm tra ngoại tuyến bằng khung hex từ DevTools:** lưu chuỗi hex bắt đầu bằng `33 CC 14 ...` vào file `frame.hex` rồi chạy:
  ```bat
  rustinbox.exe --replay-hex frame.hex
  ```
