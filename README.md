# RustNotiFB

[Tiếng Việt](#tiếng-việt) · [English](#english) · [Releases](https://github.com/thuyetabd/RustNotiFB/releases)

## Tiếng Việt

RustNotiFB là ứng dụng viết bằng Rust, chạy nền trên Windows để theo dõi tin nhắn gửi đến Fanpage Facebook. Khi có tin nhắn mới, ứng dụng phát chuông và hiện thông báo Windows. Bạn có thể bật tự khởi động cùng Windows và dùng tệp WAV riêng làm âm báo.

### Tải và thiết lập trên Windows x64

1. Vào [Releases](https://github.com/thuyetabd/RustNotiFB/releases) và tải gói Windows x64 trong mục **Assets**, rồi giải nén vào một thư mục riêng.
2. Sao chép `config.example.json` thành `config.json`. Nếu quản lý nhiều Fanpage, điền `page_id` của trang muốn theo dõi. Bạn có thể lấy giá trị này từ tham số `asset_id` trong URL của Meta Business Suite.
3. Từ phiên đăng nhập Meta Business Suite của bạn, xuất cookie ở dạng JSON và lưu thành `cookies.json` cùng thư mục với `rustnotifb.exe`. Giữ tệp cookie trên máy vì tệp chứa thông tin phiên đăng nhập.
4. Mở `rustnotifb.exe`. Nếu cần xem nhật ký kết nối, chạy `run-debug.bat` hoặc dùng lệnh bên dưới.

### Lệnh và tùy chỉnh

| Lệnh | Tác dụng |
| --- | --- |
| `rustnotifb.exe --test-bell` | Thử chuông và thông báo Windows |
| `rustnotifb.exe --debug` | Xem nhật ký kết nối |
| `rustnotifb.exe --install-autostart` | Bật chạy nền khi đăng nhập Windows |
| `rustnotifb.exe --remove-autostart` | Tắt tự khởi động |
| `rustnotifb.exe --replay-hex frame.hex` | Kiểm tra ngoại tuyến một khung dữ liệu hex |

Để dùng âm báo riêng, đặt tệp WAV cạnh `rustnotifb.exe` và điền tên tệp vào `bell_wav_path` trong `config.json`. Đặt giá trị thành `null` để dùng âm báo tích hợp.

### Biên dịch từ mã nguồn

Cài Rust với toolchain MSVC trên Windows, rồi chạy `build.bat` hoặc `cargo build --release` ở thư mục gốc. Tệp chạy nằm tại `target/release/rustnotifb.exe`. Workflow **Build RustNotifb Windows EXE** trong tab [Actions](https://github.com/thuyetabd/RustNotiFB/actions) cũng chạy kiểm thử và đóng gói bản Windows x64.

## English

RustNotiFB is a Windows background app written in Rust that monitors incoming messages to your Facebook Page. It plays a sound and shows a Windows notification when a new message arrives. You can start it automatically with Windows and use your own WAV file as the alert sound.

### Download and set up on Windows x64

1. Open [Releases](https://github.com/thuyetabd/RustNotiFB/releases), download the Windows x64 package under **Assets**, and extract it to its own folder.
2. Copy `config.example.json` to `config.json`. If you manage multiple Pages, set `page_id` for the Page you want to monitor. You can find the ID in the `asset_id` parameter of the Meta Business Suite URL.
3. Export cookies as JSON from your signed-in Meta Business Suite session and save them as `cookies.json` alongside `rustnotifb.exe`. Keep the cookie file on your computer because it contains session credentials.
4. Open `rustnotifb.exe`. To view connection logs, run `run-debug.bat` or use the command below.

### Commands and customization

| Command | What it does |
| --- | --- |
| `rustnotifb.exe --test-bell` | Tests the sound and Windows notification |
| `rustnotifb.exe --debug` | Shows connection logs |
| `rustnotifb.exe --install-autostart` | Starts the app in the background when you sign in to Windows |
| `rustnotifb.exe --remove-autostart` | Disables automatic startup |
| `rustnotifb.exe --replay-hex frame.hex` | Tests a hex-encoded data frame offline |

For a custom alert sound, place a WAV file alongside `rustnotifb.exe` and set `bell_wav_path` in `config.json` to its filename. Set it to `null` to use the built-in sound.

### Build from source

Install Rust with the MSVC toolchain on Windows, then run `build.bat` or `cargo build --release` from the repository root. The executable is written to `target/release/rustnotifb.exe`. The **Build RustNotifb Windows EXE** workflow in [Actions](https://github.com/thuyetabd/RustNotiFB/actions) also runs the tests and packages the Windows x64 build.


## Đóng góp / Contributing

Bạn có thể mở [Issue](https://github.com/thuyetabd/RustNotifb/issues) để báo lỗi hoặc đề xuất tính năng. Để góp mã, hãy fork repo, tạo nhánh riêng, chạy `cargo test` trên Windows và gửi pull request vào `main`.

Open an [issue](https://github.com/thuyetabd/RustNotifb/issues) to report a bug or suggest a feature. To contribute code, fork the repository, create a branch, run `cargo test` on Windows, and open a pull request against `main`.

## Giấy phép / License

Mã nguồn được phát hành theo [giấy phép MIT](LICENSE). This project is released under the [MIT License](LICENSE).
