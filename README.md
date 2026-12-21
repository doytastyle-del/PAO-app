<p align="center">
  <img src="assets/icons/pao_logo_256.png" alt="PAO" width="128" />
</p>

<h1 align="center">PAO</h1>
<h3 align="center">Trình dựng video cho người bán hàng trên TikTok, Reels và Shorts, chạy ngay trên máy.</h3>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/Gi%E1%BA%A5y%20ph%C3%A9p-AGPL%20v3-0568FD?style=flat&labelColor=212123" alt="Giấy phép: AGPL-3.0-or-later" /></a>
  <img src="https://img.shields.io/badge/macOS-Apple%20silicon-212123?style=flat" alt="macOS Apple silicon" />
  <img src="https://img.shields.io/badge/Phi%C3%AAn%20b%E1%BA%A3n-0.2.12-0568FD?style=flat&labelColor=212123" alt="Phiên bản 0.2.12" />
</p>

## PAO là gì

PAO là app dựng video tiếng Việt, làm cho người bán hàng online: cắt ghép, phụ đề, lồng tiếng, nhãn giá và mẫu video bán hàng có sẵn. Không logo chìm, không cần tài khoản, video không tải lên đâu cả. Phụ đề, giọng đọc tiếng Việt và tách nền đều chạy trên máy.

## Có gì trong PAO

- **Trợ lý Claude trong app:** nhờ bằng lời để cắt, ghép, thêm chữ, hiệu ứng, phụ đề karaoke, lồng tiếng, nhạc nền. Chạy bằng tài khoản Claude của bạn (Claude Code), đăng nhập và đăng xuất ngay trong khung chat.
- **Mẫu video bán hàng:** Flash sale, Giới thiệu sản phẩm, Review nhanh, Đập hộp. Chọn mẫu, chọn clip là có video.
- **Phụ đề tự động:** Whisper large-v3-turbo nghe tiếng Việt, chia câu kiểu TikTok, hiệu ứng chữ, tự tô màu từ khoá bán hàng (giảm giá, freeship, 199k, -50%).
- **Giọng đọc tiếng Việt:** Piper và Mimic 3 chạy trên máy. Giá, phần trăm, số điện thoại được đọc đúng kiểu người bán hàng nói ("199k" thành "một trăm chín mươi chín nghìn").
- **Giọng đọc tiếng Mông Cổ:** Orpheus (giọng nam, chạy trên máy) và ElevenLabs (giọng nữ và nam, qua mạng với khoá API của bạn).
- **Âm thanh:** kho âm thanh có sẵn (tiếng vút, ting ting, nhạc nền), xoá khoảng lặng, tự giảm nhạc khi có giọng nói.
- **Chữ và nhãn:** font đủ dấu tiếng Việt, nhãn SALE, GIÁ SỐC, FREESHIP, MUA NGAY, giá cũ gạch ngang.
- **Khung hình:** tự canh khung theo người, vùng an toàn TikTok/Reels, hoạt ảnh vào, ra, lặp.
- **Xuất video:** preset TikTok / Reels / Shorts 1080×1920, nhớ thư mục xuất lần trước.
- **Cho AI agent:** máy chủ MCP có sẵn (`PAO --mcp`) để Claude Code và các agent khác dựng video.

Hướng dẫn đầy đủ: [docs/HUONG-DAN-PAO.md](docs/HUONG-DAN-PAO.md).

## Cài đặt

PAO hiện chạy trên **macOS 12 trở lên, máy Apple silicon (M1 trở lên)**. Giọng Mông Cổ Orpheus cần macOS 13.3 trở lên.

Cách nhanh nhất: tải `PAO-macos-arm64.zip` ở [bản mới nhất](https://github.com/doytastyle-del/PAO-app/releases/latest), giải nén rồi kéo `PAO.app` vào thư mục Ứng dụng. Lần đầu mở, chuột phải vào PAO › Mở › Mở, vì bản này chưa được Apple chứng nhận. FFmpeg đã kèm sẵn trong app. Các mô hình (phụ đề, giọng đọc, tách nền) không nằm trong file tải: khi cần, vào Cài đặt của PAO và bấm Tải xuống ở mô hình đó.

Muốn tìm sản phẩm bán chạy ngay trong PAO thì tải thêm [Săn hàng win](https://github.com/doytastyle-del/san-hang-win) vào thư mục Tài liệu.

## Dựng từ mã nguồn

Cần Rust 1.93 trở lên, FFmpeg 7 trở lên, cmake và trình biên dịch C++ (Xcode Command Line Tools).

```sh
brew install ffmpeg cmake dylibbundler
git clone https://github.com/doytastyle-del/PAO-app.git
cd PAO-app

# Chạy thử cửa sổ dựng video
(cd src && cargo run -p concat)

# Đóng gói PAO.app mang sang máy khác được (FFmpeg nằm sẵn trong app)
scripts/build-llama-server.sh            # llama-server cho giọng Mông Cổ Orpheus
scripts/bundle-pao-macos.sh --portable   # ra dist/PAO.app
```

Gói Rust của app vẫn tên `concat` vì PAO dựng tiếp trên mã nguồn Concat; tên app, biểu tượng và giao diện là của PAO.

Kiểm tra trước khi commit:

```sh
cd src
cargo test
cargo clippy --all-targets -- -D warnings
python3 ../scripts/locales.py --check   # khi sửa chữ trên giao diện
```

## Riêng tư

PAO không gửi gì về máy chủ của Concat: không kiểm tra cập nhật, không gửi dữ liệu dùng app. Mạng chỉ dùng khi bạn tải mô hình, khi Trợ lý Claude gọi tới Claude, và khi bạn chọn giọng ElevenLabs.

## Giấy phép và nguồn gốc

PAO là **bản sửa đổi của [Concat](https://github.com/jub0t/Concat)**, trình dựng video mã nguồn mở của Jareer Abdullah và các cộng tác viên. PAO tách ra từ Concat 0.2.12 và được sửa từ tháng 11/2026: Việt hoá, đổi tên và logo, thêm mẫu bán hàng, giọng đọc tiếng Việt và tiếng Mông Cổ, trợ lý Claude.

- Mã nguồn theo giấy phép **[AGPL-3.0-or-later](LICENSE)**, như Concat. Ai nhận được PAO cũng có quyền nhận mã nguồn của nó.
- Tên và logo Concat thuộc tác giả Concat ([TRADEMARK.md](TRADEMARK.md)), nên PAO dùng tên và logo riêng.
- Giấy phép của các thư viện và mô hình đi kèm: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
