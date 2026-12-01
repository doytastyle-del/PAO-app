# TODO: tính năng CapCut cho người làm video ngắn Việt Nam

## Trạng thái (cập nhật 2026-11-29, nhánh `vi-capcut`, app tên PAO)

**Đã xong (ngoài danh sách gốc):**
- Giao diện tiếng Việt hoàn chỉnh; app tự mở theo ngôn ngữ hệ thống.
- Chế độ sửa trực tiếp (live mode, PR #601 cộng phần gia cố).
- Khung chat Trợ lý Claude (⌘J) chạy bằng Claude Code của người dùng; chọn được Sonnet, Opus, Haiku, Fable, mặc định theo gói Claude, hoặc ID tùy ý.
- Đổi tên thành PAO; không gọi máy chủ nào của Concat.

**Upstream đã có, merge về rồi:** cắt theo nhịp nhạc (`beats.cut`), sticker, mẫu dựng (template), tách giọng, nhập dự án CapCut. Mục "khớp nhịp nhạc" trong phần Để sau coi như xong.

**Đợt 1:**

| # | Việc | Trạng thái |
|---|---|---|
| 1 | Giọng đọc tiếng Việt: Piper và Mimic 3, ghi rõ giấy phép từng giọng | xong; mặc định Piper (sai 15% từ, Mimic 3 sai 41%); chỉ Mac Apple silicon và Linux |
| 2 | Chuẩn hoá văn bản tiếng Việt trước khi đọc | xong (`vi_text`) |
| 3 | Whisper large-v3-turbo, mặc định phụ đề `vi` | xong; turbo sai 7,5% từ trên FLEURS tiếng Việt, `small` sai khoảng 25% |
| 4 | Font và mẫu chữ đủ dấu tiếng Việt | xong: 4 font OFL, mượn font theo cả từ, kệ 7 mẫu "Tiếng Việt" |
| 5 | Đọc hàng loạt phụ đề thành giọng | xong: menu chuột phải "Đọc thành giọng" trên tiêu đề/phụ đề, đọc nhanh tới 1,3× nếu dài hơn chữ, một lần hoàn tác |
| 6 | Mốc thời gian từng chữ, phụ đề cụm ngắn kiểu TikTok | xong: mốc từng từ từ token Whisper (ghép theo byte, đúng chữ có dấu); bảng Phụ đề có Độ dài: Cả câu / Cụm ngắn (mặc định) / Từng từ |
| 7 | Hiệu ứng chữ karaoke, hiện dần | xong: gói `concat.word-highlight` (tô chữ đang đọc, karaoke tô dần, hộp màu sau chữ) và `concat.word-appear` (hiện dần, chữ chưa tới có thể mờ); bảng Phụ đề có Hiệu ứng chữ, khớp mốc từng từ; khung chữ ôm cả dấu chồng tiếng Việt, viền và bóng; nền chữ không bị khoét |
| 8 | Tự cắt khoảng lặng | xong: lệnh `keepSpans`, dò tiếng nói bằng Silero, `clips.cutSilences` cho API và Trợ lý, nút trong Thuộc tính › Âm thanh |
| 9 | Tên hiệu ứng, bộ lọc, chuyển cảnh bằng tiếng Việt | xong: bảng `locales/effects/vi.json` (156 tên và mô tả, 40 kệ, 130 nhãn núm, 54 lựa chọn), tìm kiếm không dấu ("mo" ra "Làm mờ", gõ tiếng Anh cũng ra) |
| 10 | Trợ lý Claude tự làm phụ đề từ giọng nói (kèm karaoke) | xong: MCP `captions_transcribe` (nghe clip, chờ có tiến độ, bản dài chia trang), `captions_place` (đặt theo job, chỉ gửi dòng nghe nhầm, có Độ dài, Hiệu ứng chữ, tô từ khoá; theo kiểu chữ, vị trí và cỡ đang chọn trong bảng Phụ đề, trừ khi Trợ lý tự nêu vị trí hay cỡ), `captions_cancel`; dừng nghe khi đổi cuộc chat; làn phụ đề hơn 30 câu được tóm gọn trong kết quả các công cụ trả về cho Trợ lý, đọc từng trang bằng `timeline_read` kèm `lane` |
| 11 | Tự giảm nhạc khi có giọng | xong: menu chuột phải trên clip âm thanh (giảm âm lượng clip này khi có giọng nói / xoá keyframe âm lượng; mờ đi trên clip giọng đọc) (dò giọng bằng Silero, giảm còn 0,25 ≈ -12 dB, vào 0,15 s, ra 0,4 s, một lần hoàn tác); API `clips.autoDuck`, MCP `clip_auto_duck`; giảm chồng lên keyframe âm lượng có sẵn (lấy mức thấp hơn), xuất được cả bài nhạc dài (biểu thức FFmpeg dạng cây cân bằng) |
| 12 | Hoạt ảnh vào/ra/lặp | xong: upstream đã có (#369, vẽ giống nhau ở xem trước và xuất); PAO thêm lệnh `setClipMotion` và MCP `clip_animate` cho Trợ lý, cắt/gộp clip giữ đúng hoạt ảnh vào ở mảnh đầu, ra ở mảnh cuối |
| 13 | Preset xuất TikTok/Reels/Shorts, nhớ thư mục xuất, vùng an toàn TikTok | xong: preset TikTok / Reels / Shorts (1080×1920, H.264 10 Mbps) và YouTube 16:9, nhớ thư mục xuất (#627), nút vùng an toàn trên khung xem trước 9:16 |
| 14 | Tô màu từ khoá bán hàng trong phụ đề | xong: công tắc "Tô màu từ khóa bán hàng" trong bảng Phụ đề (giọng nói, kịch bản, SRT); từ bán hàng, giá, phần trăm; màu theo `word_look`, cụm bị cắt đôi vẫn tô cả hai; Trợ lý dùng được qua `keywords` |
| 15 | Kệ "Nhãn bán hàng" (SALE, FREESHIP, -50%…) | xong: 15 nhãn, kệ riêng trong trang Chữ |
| 16 | Trợ lý Claude lồng tiếng (đọc tiêu đề, đọc kịch bản) | xong: MCP `titles_read_aloud` (đọc tiêu đề hoặc cả làn phụ đề đúng chỗ, nhanh tới 1,3× cho vừa) và `voiceover_add` (đọc kịch bản từ một mốc); giọng Piper/Mimic 3 tiếng Việt; một lần hoàn tác; cửa sổ và Trợ lý dùng chung bộ chia câu và lệnh `placeFiles`; không đọc chồng lên lượt đọc của người dùng |
| 17 | Dịch nốt 303 chuỗi tiếng Anh còn lộ trong giao diện | xong: chữ trong Slint (tên hệ chữ của mẫu chữ, tìm được bằng tên Việt), thông báo và lỗi của cửa sổ, lệnh bị từ chối; lỗi từ crate dưới dịch qua bảng `locales/messages/vi.json` (277 mẫu) mà không sửa crate đó. Giữ tiếng Anh có chủ ý: đơn vị, tên định dạng, thương hiệu, tên mẫu chữ |
| 18 | Mẫu dựng video bán hàng 9:16 đi kèm app | xong: 4 mẫu biên dịch sẵn trong app (Flash sale, Giới thiệu sản phẩm, Review nhanh, Đập hộp), kệ "Mẫu có sẵn" trong trang Mẫu: chọn mẫu, chọn clip là ra dự án mới |
| 19 | Tự canh khung 9:16 theo người (video quay ngang) | xong: menu chuột phải "Tự canh khung theo người" / "Bỏ canh khung" trên clip video; tìm người bằng model selfie có sẵn (không tải gì), keyframe vị trí ngang lướt mượt; `clips.reframe` cho API, MCP `clip_reframe` cho Trợ lý |
| 20 | Hướng dẫn dùng PAO bằng tiếng Việt | xong: `docs/HUONG-DAN-PAO.md` |

**Đã làm thêm (2026-11-28, tối):**
- Đọc thành giọng và Đảo ngược clip có dòng "Dừng đọc thành giọng" / "Dừng đảo ngược" trong menu chuột phải khi đang chạy; dừng chỉ lượt của cửa sổ, không đụng lượt của Trợ lý.
- Trợ lý chỉ lồng tiếng bằng giọng tiếng Việt (Piper, rồi Mimic 3) khi không chỉ định model, chưa có giọng Việt thì báo cần tải; mỗi lượt đọc ghi rõ model đã đọc.
- Phụ đề Trợ lý đặt theo kiểu chữ, vị trí, cỡ, độ dài, hiệu ứng chữ và công tắc tô từ khoá đang chọn trong bảng Phụ đề, trừ khi Trợ lý tự nêu; làn phụ đề quá 30 dòng được tóm tắt trong câu trả lời công cụ, `timeline_read` đọc theo trang.
- Lấy các tính năng mới nhìn thấy được của Concat 0.2.13 trở về sau (port tay, không gộp mô hình `concat-doc`): tab Phụ đề riêng có biểu tượng, Cài đặt › Chung › "Nhấp chuột di chuyển đầu phát", xem trước toàn màn hình (⌘⇧F), nút "Đầu phát bám dính". Không lấy thẻ "Concat Hub".
- Đổi tên còn sót sang PAO: bản dịch (tiếng Hàn, Hungary, Croatia, Ba Lan), lời Trợ lý và máy chủ MCP, thông báo của bộ máy, nhật ký và tên tệp nhật ký, thư mục dữ liệu riêng `app.pao.editor` (lần đầu chạy sao từ thư mục của Concat bằng bản nhân bản APFS), chỗ lưu dự án mới không còn gợi ý `~/Desktop/Concat`. Giữ tên Concat có chủ ý: dòng ghi công AGPL, `concat.json` / `concat.lock`, mã hiệu ứng `concat.*`, khoá `concat` trong tệp và trong câu trả lời phiên bản, biến `CONCAT_*`.

**Đã làm thêm (2026-11-29):**
- `captions_add` (Trợ lý tự gõ phụ đề) theo bảng Phụ đề như `captions_place`: kiểu chữ, cỡ, vị trí, hiệu ứng chữ, công tắc tô từ khoá, trừ khi Trợ lý tự nêu. Đi qua phương thức API mới `captions.add`; nhập SRT trong cửa sổ và Trợ lý dùng chung một hàm dựng phụ đề (`written_cues`).
- Dừng nhanh hơn: tải model đang treo mạng nhận lệnh Dừng trong khoảng 0,1 giây (kết nối và đọc mạng chạy trên luồng riêng), không còn chờ 30 giây; đảo ngược clip dừng được cả lúc đọc âm thanh vào lẫn lúc ghép hình với tiếng, bỏ tệp dở.
- Đổi tên nốt: chữ của công cụ dòng lệnh `concat-cli` (PAO API), tên ứng dụng gửi kèm yêu cầu mạng, dòng nhật ký Android (và bài chạy thử Android tìm đúng dòng đó), thông báo của bài chạy thử Trợ lý.
- Sửa theo vòng soát: trạng thái "đang xem Phụ đề / Âm thanh" của thư viện được xoá cả khi thu về dock hẹp hay bỏ, đổi ô thư viện (thả tệp âm thanh không còn đi nhầm chỗ); bản nháp Trợ lý mở lại thì con trỏ ở cuối; lệnh "nhảy tới Media" lúc không có thư viện trên màn hình được giữ cho thư viện mở sau; trên Windows, liên kết trỏ ngược vào thư mục của Concat không còn làm việc sao chép lặp vô tận.

**Kho âm thanh có sẵn (2026-11-29):**
- Kệ "Âm thanh có sẵn" trong trang Âm thanh, mở ra là thấy, chia 8 nhóm: Tiếng vút, Va chạm, Dâng trào, Tiếng bật, Chuông & ting ting, Vui nhộn, Âm thanh môi trường, Nhạc. 84 âm thanh (18,8 MB: 14 tiếng vút, 12 va chạm, 8 dâng trào, 12 tiếng bật, 12 chuông & ting ting, 10 vui nhộn, 6 âm thanh môi trường dạng vòng lặp, 10 bản nhạc nền 1-1,5 phút) đi kèm app (`concat-host/sounds/`, nhúng vào bản máy tính bằng `build.rs`), không cần mạng, tất cả CC0: 53 âm thanh PAO tự tổng hợp, còn lại từ Kenney và OpenGameArt (từng mục kiểm giấy phép CC0 trên trang gốc, xem `sounds/README.md`). Âm lượng đã chuẩn hoá: hiệu ứng đỉnh -1 dBFS, nhạc -14 LUFS, môi trường -20 LUFS. Thẻ có sóng âm vẽ sẵn, nhấp để nghe, + để thêm tại đầu phát, kéo thả vào dòng thời gian.
- Trợ lý dùng được qua MCP `sounds_list` và `sound_add` (API `sounds.list`, `sounds.place`): đặt một âm thanh tại một mốc, tệp chép vào dự án, một bước hoàn tác.
- Đã tải sẵn mọi model PAO dùng từ nơi phát hành (Whisper đủ 7 bản, Piper, Mimic 3, Chatterbox, 7 model hình và tách giọng); Claude Code chuyển máy chủ MCP sang PAO.

**Đăng nhập Claude trong app (2026-11-30):**
- Cài đặt › Tự động hóa › Tài khoản Claude: hiện email và gói đang đăng nhập, có nút Đăng nhập (mở trang Anthropic trong trình duyệt bằng `claude auth login --claudeai`, nhận cả mã dán vào), Huỷ, Mở lại trang đăng nhập, và Đăng xuất (`claude auth logout`, dừng cuộc chat đang chạy). Thẻ "chưa đăng nhập" của Trợ lý có nút Đăng nhập, đăng nhập xong Trợ lý tự chạy lại. Email chỉ để hiện, không lưu, không ghi log.

**Giọng đọc tiếng Mông Cổ (2026-11-30):**
- OmniVoice (k2-fsa) chạy trong app bằng ONNX Runtime, hai giọng làm sẵn: Saran (nữ, giọng 3200) và Bat (nam, giọng 3201), mô hình `omnivoice-int8`. Chấm bằng mô hình nghe wav2vec2 tiếng Mông Cổ trên ba câu bán hàng: sai 8,2% (nữ) và 11,7% (nam) số ký tự; người thật đọc cũng sai khoảng 9-10%, MMS của Meta sai 28,7%, giọng VITS Bokhbat (Apache-2.0, giọng chạy trên máy duy nhất cho phép thương mại) tốt nhất 25%. Đọc 1 giây tiếng mất khoảng 1,4 giây trên CPU M5.
- Giấy phép trọng số OmniVoice là CC BY-NC 4.0 (nhóm tác giả xác nhận ở issue #258), nên Cài đặt và bảng Đọc thành giọng ghi "chỉ dùng cho video không bán hàng"; bộ giải mã âm thanh Higgs Audio v2 theo giấy phép cộng đồng của Boson AI (ghi công trong THIRD_PARTY_NOTICES.md và README.txt của thư mục mô hình).
- Tệp mô hình do PAO tự xuất (`scripts/omnivoice/`: backbone kèm mặt nạ hai chiều như `generate()` gốc, nén int8 theo kênh 617 MB, bộ giải mã 87 MB) nên chưa có nơi tải: chép thư mục `omnivoice-int8` bằng tay; nút Tải xuống báo điều đó.
- Trợ lý và MCP biết dùng `model: omnivoice-int8`, `voice: 3200/3201` cho tiếng Mông Cổ.
- Chưa làm: đọc số tiếng Mông Cổ thành chữ; giọng cho phép bán hàng thì cần dịch vụ có giấy phép thương mại (Azure mn-MN, ElevenLabs) hoặc chờ OmniVoice ra bản thương mại.
- Giọng Mông Cổ dùng bán hàng: Chimege (công ty Mông Cổ), đọc qua mạng bằng token của người dùng (`chimege.rs`, mô hình `chimege-mn`, giọng 3300 = `FEMALE2v2`). Gọi `POST api.chimege.com/v1.2/synthesize` như các dự án trên GitHub gọi (Token, Voice-id, Speed, Sample-Rate), từng câu tối đa 200 ký tự, ghép bằng 0,15 s im lặng; test bằng máy chủ giả. Token nhập ở Cài đặt › Lời đọc, lưu trong prefs, không ghi log. Chưa thử với token thật; danh sách giọng khác của Chimege phải xem trong console sau khi đăng nhập.
- Orpheus Mông Cổ (Dorjzodovsuren/MongolianTTS_elevenlabs_v6, Orpheus 3B trên Llama 3.2, giọng nam Bataa) chạy trong app: `orpheus.rs` tự khởi động `llama-server` (llama.cpp tự dựng tĩnh, Metal, kèm trong PAO.app; `scripts/build-llama-server.sh`) trên cổng loopback có khoá riêng, gửi lời nhắc như demo của tác giả, nhận mã SNAC, giải mã bằng ONNX. Q8_0 3,5 GB: sai 5,8% trên đoạn quảng cáo (rõ nhất), đọc khoảng 2,3 giây cho 1 giây tiếng trên M5. Mô hình do tác giả dạy bằng giọng ElevenLabs tổng hợp: app ghi "kiểm tra trước khi bán hàng". `mn_text.rs` đổi số, giá, phần trăm thành chữ tiếng Mông Cổ (dạng đứng trước danh từ), dùng cho cả OmniVoice và Orpheus.
- Đã gỡ (2026-12-01), cho nhẹ máy: OmniVoice (giấy phép cấm thương mại) và Chimege (đọc qua mạng, trả phí). Tiếng Mông Cổ chỉ còn Orpheus. Mã cũ còn trong lịch sử git (5f07cef6, 69a70063).
- Giọng Mông Cổ qua ElevenLabs (2026-12-01): `elevenlabs.rs`, mô hình `elevenlabs-mn`, Eleven v4 với `language_code: mn`, giọng 3500 = Sarah (nữ), 3501 = George (nam), giọng có sẵn ở mọi tài khoản. Trả về PCM 24 kHz, mỗi lần tối đa 1000 ký tự, chữ được `mn_text` đổi số thành chữ trước. Khoá nhập ở Cài đặt › Lời đọc (ẩn như mật khẩu), lưu trong prefs, không ghi log; máy chủ MCP chạy ngầm cũng đọc khoá từ prefs. Không đọc lại nhanh hơn để vừa tiêu đề vì mỗi lần đọc đều tốn ký tự. Gói miễn phí không được dùng thương mại; giọng clone tức thì cần gói trả phí.
- Đã rà sâu GitHub và Hugging Face: không có giọng Mông Cổ chạy trên máy nào vừa được bán hàng vừa rõ hơn Bokhbat (25%). SpeechT5 Mông Cổ (MIT) 36%; MongolianTTS_elevenlabs_v6 dạy bằng giọng ElevenLabs tổng hợp nên không dùng; Orpheus v7 để riêng tư.

**Còn hạn chế:**
- Các nút trong cửa sổ và vùng an toàn chưa có người bấm thử; mọi tính năng chạy thật qua MCP trên bản cài (kèm Whisper large-v3-turbo và giọng Piper thật).
- Đảo ngược clip: bước ghi phần cuối tệp (đưa chỉ mục lên đầu tệp, vài giây) không dừng giữa chừng.

**Hoãn:** gộp hẳn upstream từ 0.2.13. Upstream đã xoá `concat-project` và thay bằng `concat-doc` (67 tệp xung đột khi gộp thử); PAO sửa nhiều trên `concat-project`, nên phải chuyển toàn bộ phần của PAO sang mô hình mới. Các tính năng nhìn thấy được của upstream đã port tay ở trên; phần còn lại là tái cấu trúc bên trong (Android, Windows, API chỉ JSON-RPC), làm thành một đợt riêng nếu cần.

---

Khảo sát ngày 2026-11-03, trên code `main` tại `f2a26081`, trùng với `jub0t/Concat` main lúc khảo sát. Đối tượng: người Việt làm TikTok, Reels và Shorts để bán hàng hoặc làm marketing.

**Nguồn đã đọc:**
- `README.md`, `docs/MCP.md`, `docs/AUDIO_LIBRARY.md`.
- Các audit `audit/AUDIT-2026-10-24.md`, `audit/2026-10-24/*` và `audit/2026-10-20/product-distribution.md`.
- Code trong `src/crates/`.
- `gh issue list` (191 issue mở) và `gh pr list` (25 PR mở) của `jub0t/Concat`, cùng `git log -60`.

**Về CapCut:** người dùng yêu cầu không mở app, nên app không được mở hay chụp lại. Cột CapCut viết theo hiểu biết về CapCut desktop. Bản đã cài là 9.5.4646 theo `Info.plist`; SKILL ghi 9.4.0, đã cũ.

## Đã kiểm chứng trong đợt khảo sát

Mọi thứ dưới đây chạy trong scratchpad, không đụng file nào của repo.

- **Giọng Piper `vi_VN-vais1000-medium` bản int8 chạy được qua sherpa-onnx 1.13.7.** Đây đúng là crate dự án đang dùng, cấu hình `OfflineTtsVitsModelConfig`.
  - Nạp model mất 0,8 s. Đọc 6,7 s âm thanh mất 1,0 s trên CPU M-series. Tần số mẫu 22 050 Hz.
  - Đọc ngược bằng whisper `small` (`-l vi`) ra gần đúng nguyên văn: "Xin chào các bạn, hôm nay mình giới thiệu sản phẩm mới. Giá chỉ còn 199.000 đồng, bấm vào **giò** hàng để mua ngay nhé." Chỉ sai một thanh: "giỏ" thành "giò".
  - Cao độ trung vị khoảng 225 Hz, nên nhiều khả năng là giọng nữ (ước lượng thô).
- **Giọng Mimic 3 `vi_VN-vais1000_low` cũng chạy được, nhưng kém hơn.** Đọc ngược ra "giới thiệ**m**", "**xái** chỉ còn", "mua ngay **nhét**".
- **Số và ký hiệu đọc sai nếu đưa thô vào TTS.** Câu "Giá 199k, giảm 50%, gọi 0912 345 678." đọc ngược ra "giá 190/99-50% cõi 09/1-340-578". Vì vậy cần chuẩn hoá văn bản (việc 2).
- **Độ phủ dấu tiếng Việt của font kèm theo.** Đo bằng cách đọc bảng `cmap` của từng file trong `src/crates/concat-text/fonts/` với 134 chữ có dấu.
  - Đủ dấu: Hanken Grotesk, Inter, Montserrat, Anton, Bangers, Lobster, Pacifico, Space Grotesk, Black Ops One, Bungee Hairline, Google Sans Code.
  - Thiếu dấu (thường thiếu ơ, ư, ả, ạ, ằ…): **18/30 mẫu chữ Latin**. Đó là `concat.atomic`, `blackletter`, `block`, `candy`, `cartoon`, `editorial`, `fashion`, `friendly`, `handwritten`, `marker`, `mystery`, `notes`, `pixel`, `poster`, `scribble`, `stencil`, `western` và `zoo`.
  - Bộ dựng chữ mượn chữ thiếu từ font khác (`concat-text/src/lib.rs:565-620`). Kết quả là chữ Việt bị lẫn hai kiểu font trong một từ.
- **Mã băm và kích thước model** (GitHub release digest và HF `x-linked-etag`):

  | Gói | Byte | sha256 |
  |---|--:|---|
  | `vits-piper-vi_VN-vais1000-medium-int8.tar.bz2` | 21 574 925 | `60e8b82a27cfb9bfa527f5789f0879d02ec73a7397659973b937c823c326d5dd` (đã tự băm lại, khớp) |
  | `vits-piper-vi_VN-vais1000-medium.tar.bz2` | 67 154 040 | `fa1367710767d36ed5cf13b4a449e20c35ffd12791c2e47c2e64142bfa55551a` |
  | `vits-mimic3-vi_VN-vais1000_low.tar.bz2` | 66 821 421 | `8dcad0d5902bea5bd62994eac0275355ce2cc755232e6d1505bedaace49d2a1f` (tự băm) |
  | `ggml-large-v3-turbo-q5_0.bin` tại commit `5359861c…` mà bảng whisper đang ghim | 574 041 195 | `394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2` |

  Gói Piper int8 có sẵn `vi_VN-vais1000-medium.onnx`, `tokens.txt`, `espeak-ng-data/` và `MODEL_CARD`, nằm dưới thư mục trùng tên gói. Cấu trúc này hợp với `download_model` hiện có (`tts.rs:603-690`).

## Bảng tóm tắt

Ký hiệu: ✅ có · 🟡 có một phần hoặc yếu · ❌ chưa có · 🚧 upstream đang làm, nên tránh.

| Tính năng CapCut | Concat | Tham chiếu | Còn thiếu |
|---|:-:|---|---|
| Cắt, tách, xoá trái/phải, ripple, đóng băng khung, đảo ngược, xoay, lật | ✅ | `concat-project/src/commands/mod.rs` (`SplitClips`, `RemoveClips{ripple}` :675, `FreezeFrame`); `concat-host/src/reverse.rs` | Nhóm clip (#557), marker (#501) |
| Tốc độ và đường cong tốc độ (preset Flash, Hero, Bullet, Montage) | ✅ | `concat-project/src/speed.rs`; `concat/src/speed_ramp.rs` | Tối đa 16× (PR #585 nâng lên 100×); slow-mo mượt bằng optical flow (#547, #644) |
| Keyframe và đường cong | ✅ | `model.rs` `ClipKey`; `ui/workspace/keyframes-pane.slint` | Thao tác keyframe trên điện thoại còn yếu (#443) |
| Khung 9:16, 1:1, 4:5, 3:4, 16:9; nền mờ (Canvas) | ✅ | commit `23897dd8`; `SetTimelineVideo` / `SetTimelineBackground` (`commands/mod.rs:830-842`) | **Tự canh khung theo chủ thể (auto reframe)** ❌ |
| Video lồng video, chế độ hoà trộn, cắt khung, mặt nạ hình | ✅ | `model.rs:1985-1999` (`blend`, `crop`, `mask`); `concat/src/studio/masking.rs` | Bám chuyển động cho PiP và mặt nạ (PR #157 đã đóng ngày 28/10, chưa merge; không còn ai làm); kéo cắt khung trên preview (#487) |
| Xoá phông AI, cọ chọn vùng | ✅ | `concat-vision` (RVM, ISNet, SlimSAM) | Chọn vùng bằng câu lệnh chữ (#215) |
| Khoá màu (chroma key) | ✅ | `packages/concat.chroma-key`; commit `2b594e8e` (tự tìm màu, ống hút màu) | — |
| Chống rung, làm nét (enhance) | ✅ | `SetClipStabilize`; `concat-vision` (realesr) | — |
| Bộ lọc, hiệu ứng | ✅ | `concat-effects/packages/` (57 filter, 24 effect, 25 audio) | Hiệu ứng rung (shake, #555), hiệu ứng cơ thể, ít hiệu ứng "trend" |
| Chuyển cảnh | 🚧 | 22 gói transition; owner đang làm "transition là một clip" (`f2a26081` wip, #621) | Để owner làm xong |
| **Hoạt ảnh vào/ra/lặp cho chữ và clip** | ✅ | Upstream #369 đã merge; PAO thêm `setClipMotion`/`clip_animate` và hiệu ứng chữ theo từng chữ (việc 7) | Hoạt ảnh từng chữ cái |
| Fade video | 🟡 | `Clip.fade_in/out` chỉ làm mờ âm thanh (`model.rs:1940-1943`); fade hình phải dùng transition `fade-black/white` | Fade hình riêng (#481) |
| Chữ: font, viền, bóng, nền, đổi kiểu từng đoạn, 32 mẫu | ✅ | `concat-text`; `concat/text-presets/`; `StyleTextRange` | **18/30 mẫu Latin dùng font thiếu dấu tiếng Việt**; không có mẫu chữ động; chưa lưu được kiểu chữ riêng (#169) |
| **Phụ đề tự động** | 🟡 | whisper tiny/base/small (`concat-speech/src/transcribe.rs:177-226`); chọn được "vi" (`:101`); canh giờ bằng Silero VAD; nhập/xuất SRT (`concat/src/panes/captions.rs`) | Model lớn nhất mới là `small`, yếu với tiếng Việt (#325); chưa có mốc từng chữ, karaoke, cụm ngắn kiểu TikTok, mẫu phụ đề (#435); chưa phụ đề được nhiều clip một lần (#459) |
| Dịch phụ đề | ❌ | — | #204, #504 |
| **Đọc văn bản thành giọng (TTS)** | 🟡 | Kokoro chỉ có tiếng Anh và tiếng Trung (`tts.rs:135-178`); Pocket và Chatterbox chỉ có tiếng Anh | **Không có tiếng Việt**. PR #383 (VITS tiếng Indonesia) bị chặn vì giấy phép |
| Nhân bản giọng | 🟡 | Pocket và Chatterbox (`tts.rs:181-214`) | Chỉ tiếng Anh |
| Đổi giọng (chipmunk, robot…) | ✅ | `concat/src/panes/speech.rs` `STYLES` | — |
| Thu âm lồng tiếng | ✅ | `concat/src/panes/voiceover.rs` | Teleprompter (#213) |
| Giảm ồn, làm rõ giọng, chuẩn hoá âm lượng | ✅ | `concat.denoise`, `concat.enhance-voice`, `concat.loudness` | Tách giọng khỏi nhạc (#120) |
| Âm thanh: sóng âm, núm fade, keyframe âm lượng | ✅ | commit `a4838588` | **Tự giảm nhạc khi có giọng** (#282); xuất riêng âm thanh (PR #513) |
| **Khớp nhịp nhạc (beat)** | ❌ | — | #252, #510, #593 |
| Thư viện nhạc và hiệu ứng âm thanh | ✅ (PAO: kệ "Âm thanh có sẵn", xem Trạng thái) | Có khung (`docs/AUDIO_LIBRARY.md`, `concat-host/src/models.rs:51`), nhưng `concatapp/assets/audio/manifest.json` trả 404 nên kệ ghi "Sound library coming soon" | Nội dung CC0 |
| Sticker | 🟡 | Chỉ có hình khối (`ui/workspace/media-pane.slint:1556`) | Emoji, GIF, nhãn bán hàng (#293) |
| Mẫu dựng (template) | 🚧 | Engine có (`concat-host/src/templates.rs`, `FillSlot`, MCP `template_instantiate`); cửa sổ mới lưu được template | Thư viện mẫu và điền slot trong giao diện thuộc PR #358 (draft) |
| **Tự cắt khoảng lặng / xoá từ đệm** | ❌ | Silero VAD đã đóng gói sẵn (`concat-speech/assets/ggml-silero-v6.2.0.bin`, `transcribe.rs:374,519`) | Toàn bộ tính năng |
| Che mờ vùng (mờ, khảm) | 🟡 | `gaussian-blur`, `pixelate`, mặt nạ, lớp hiệu ứng (`AddLayerClip`) | **Chưa kiểm chứng** lớp hiệu ứng có mặt nạ thì có giới hạn vùng làm mờ không; chưa có bám đối tượng |
| Làm đẹp mặt, đổi ánh sáng | ❌ | — | Cần model, cần xét giấy phép |
| Xuất H.264, HEVC, AV1, ProRes; 4K60; 10-bit | ✅ | `concat-export/src/lib.rs` | Preset TikTok/Reels; nhớ thư mục xuất (#627) |
| Nhập project CapCut | 🚧 | PR #508 (người đóng góp Việt) | — |
| Giao diện tiếng Việt | 🟡 | `concat/locales/vi.json` | 41/959 chuỗi còn y hệt bản tiếng Anh (#642) |
| AI avatar, kịch bản thành video, video dài thành shorts | ❌ | — | Ngoài tầm gần; CapCut làm trên cloud |

**Upstream đang làm, Đợt 1 tránh:**
- Owner: transition dạng clip (#621, wip).
- PR #358: thư viện mẫu dựng.
- PR #508: nhập project CapCut.
- PR #513 và #514: xuất riêng âm thanh, xuất phần đã chọn.
- PR #601: live mode MCP.
- PR #585: tốc độ 100×.
- PR #609 (Gemini subtitle): dùng cloud, trái nguyên tắc local-first.

**Riêng PR #460 "dynamic karaoke captions"** (người đóng góp, +4 195 dòng):
- Phạm vi trộn nhiều thứ: karaoke, cắt khoảng lặng, auto-duck, bám beat, smart reframe, emoji.
- Không có mô tả, đứng từ 29/10, chưa được review. Audit 24/10 xếp vào nhóm "chờ".
- Đợt 1 coi PR này **chưa phải việc upstream đang làm thật**. Nhưng các việc 6, 7, 8 trùng phạm vi, nên phải hỏi trên #460 trước khi bắt đầu và ghi công nếu lấy code.

---

## Đợt 1

Chọn theo thứ tự: giá trị riêng cho người Việt trước, rồi đến giá trị cho video ngắn bán hàng. Mọi việc phải làm được bằng hạ tầng đã có (sherpa-onnx, whisper.cpp, Silero, `RevealMap`) và không đụng phần owner đang làm.

**Cổng chung cho mọi việc** (chạy từ `src/`, trừ khi ghi khác):
- `cargo fmt --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo nextest run --workspace`
- `cargo check -p concat` nếu đụng `.slint` hoặc giao diện.
- Từ gốc repo: `python3 scripts/locales.py --check` khi có chuỗi giao diện, và `python3 scripts/models.py --check` khi đổi model.
- File mới có đủ header SPDX.
- Chuỗi giao diện mới có bản tiếng Việt thật trong `vi.json`, không để nguyên tiếng Anh.

### 1. Giọng đọc tiếng Việt (VITS/Piper qua sherpa-onnx) · **M**

**Mô tả.**
- Thêm họ model thứ tư `Family::Vits` vào `concat-speech`. Nạp bằng `OfflineTtsVitsModelConfig { model, tokens, data_dir = espeak-ng-data }`; cấu hình này đã có trong sherpa-onnx 1.13.7 và đã chạy thử được.
- Gói đầu tiên: `vits-piper-vi_VN-vais1000-medium-int8` (21,6 MB, một giọng nữ).
- Bảng Speech hiện giọng "Tiếng Việt · nữ".
- Khi giao diện là tiếng Việt và gói đã tải, giọng mặc định là giọng Việt.

**Tiêu chí hoàn thành.**
- [ ] `models/manifest.toml` có một hàng `family = "tts"`:
  - `file = "vits-piper-vi_VN-vais1000-medium-int8.tar.bz2"`, `bytes = 21574925`
  - `sha256 = "60e8b82a27cfb9bfa527f5789f0879d02ec73a7397659973b937c823c326d5dd"`
  - `upstream = "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/vits-piper-vi_VN-vais1000-medium-int8.tar.bz2"`
  - Có `licence` và một dòng chú thích về nguồn gốc dữ liệu và quyết định giấy phép (xem phần Phụ thuộc).

  `python3 scripts/models.py --check` thoát mã 0.
- [ ] `tts.rs` có hàng `KNOWN_MODELS` cùng sha256.
  - `family_of("vits-piper-vi_VN-vais1000-medium-int8") == Family::Vits`.
  - Bảng giọng VITS có id trong một dải riêng, ví dụ 3100, không trùng 3000 mà PR #383 đã dùng.
  - `voice_family(3100) == Some(Family::Vits)`.
  - Test `voice_ids_are_unique_and_names_well_formed` và `every_known_model_is_asked_of_the_mirror_before_upstream` vẫn qua.
- [ ] Có test mới, bị `#[ignore]`, trong `concat-speech`, đọc thư mục gói đã giải nén từ biến `CONCAT_TTS_VITS_DIR`.
  - Đọc câu "Xin chào các bạn, hôm nay mình giới thiệu sản phẩm mới. Bấm vào giỏ hàng để mua ngay nhé."
  - Khẳng định `sample_rate == 22050` và thời lượng nằm trong khoảng 3–12 s.
  - Ghi ra WAV mà `concat-media` mở lại được.

  Chạy được bằng `CONCAT_TTS_VITS_DIR=… cargo test -p concat-speech -- --ignored vits`.
- [ ] Kiểm tra đọc ngược (ghi lại kết quả trong PR): ba câu không có chữ số, sinh bằng giọng mới, đưa qua whisper `small` với `language = "vi"`. WER so với văn bản gốc **≤ 10 %**, tính cả dấu. Lần đo trong khảo sát được 1 lỗi trên 27 từ.
- [ ] Giao diện:
  - Khoá mới `speech.vietnamese` có trong `en.json` và `vi.json`.
  - Có hàm thuần chọn giọng mặc định theo (ngôn ngữ giao diện, các gói đã tải), kèm unit test: giao diện `vi` cộng gói Việt đã tải cho ra 3100; giao diện `en` cho ra `af_heart` (3).
  - Câu mẫu của bảng Speech cho giọng Việt là tiếng Việt.
- [ ] `THIRD_PARTY_NOTICES.md` ghi rõ:
  - Bộ dữ liệu VAIS-1000 (CC BY 4.0, tác giả và URL ieee-dataport). Đây là điều kiện ghi công bắt buộc của CC BY.
  - Repo `rhasspy/piper-voices` (MIT).
  - espeak-ng-data đi kèm gói (GPL-3.0-or-later; tương thích AGPL).

**Đụng tới.**
- `src/crates/concat-speech/src/tts.rs`: `Family`, `family_of`, `KNOWN_MODELS`, bảng giọng, `load_vits` cạnh `load_kokoro` ở dòng 1241, nhánh trong `speak` ở dòng 835.
- `src/crates/concat-speech/src/lib.rs`: doc.
- `src/crates/concat/src/panes/speech.rs`: nhãn, giọng mặc định, câu mẫu.
- `src/crates/concat/locales/*.json`, `models/manifest.toml`, `THIRD_PARTY_NOTICES.md`.

**Phụ thuộc và giấy phép.**
- **Cổng giấy phép, cần owner quyết.** Dữ liệu VAIS-1000 là CC BY 4.0 và trọng số trên `rhasspy/piper-voices` là MIT. Nhưng `MODEL_CARD` ghi "Finetuned from U.S. English lessac voice". Dữ liệu lessac (Blizzard 2013) chỉ cấp phép nghiên cứu.
  - Đây đúng loại câu hỏi owner đã dùng để chặn #383, nên phải hỏi trước, ví dụ trên #231.
  - Nếu owner không nhận: dùng **`vits-mimic3-vi_VN-vais1000_low`** (66,8 MB, sha256 `8dcad0d5…`). Giọng này có LICENSE CC BY 4.0 và nguồn chỉ là VAIS-1000 theo `MycroftAI/mimic3-voices`. Nạp cùng đường VITS, nhưng chất lượng thấp hơn (đọc ngược sai khoảng 4 trên 27 từ).
- **Loại bỏ:**
  - `vivos-x_low`: dữ liệu CC BY-NC-SA, không cho dùng thương mại.
  - `25hours_single-low`: dữ liệu "License: Unknown", lại tinh chỉnh từ giọng `ryan` (CC BY-NC-SA).
  - MMS-TTS `vie`: CC BY-NC.
- Mirror `models-v1`: workflow `.github/workflows/models.yml` phải tải gói lên. Trước khi có mirror, app tự lùi về upstream (`concat_host::models::sources`).
- Kỳ vọng thật: một giọng nữ, chất lượng khá. Kém xa kho giọng Việt của CapCut (nhiều giọng nam, nữ, Bắc, Nam). Giọng thứ hai trở đi nằm ở mục "Để sau".
- Upstream: tận dụng hoặc ghi công phần `Family::Vits` của PR #383 nếu giống. PR đó bị chặn vì model tiếng Indonesia, không vì code.

### 2. Chuẩn hoá văn bản tiếng Việt trước khi đọc · **S**

**Mô tả.** Một hàm thuần `concat_speech::vi_text::normalize(&str) -> String` đổi số, giá, phần trăm, số điện thoại và ngày tháng thành chữ, theo cách người bán hàng hay viết. Gọi trước khi đọc mỗi khi giọng thuộc họ VITS tiếng Việt. Lý do: espeak-ng đọc "199k" và "50%" sai hẳn (xem phần Đã kiểm chứng).

**Tiêu chí hoàn thành.** Unit test trong `vi_text.rs` có đủ các cặp sau, và tất cả qua:

| Vào | Ra |
|---|---|
| `199k` | `một trăm chín mươi chín nghìn` |
| `1tr5` | `một triệu năm trăm nghìn` |
| `2tr` | `hai triệu` |
| `120.000đ`, `120,000 VNĐ`, `120000 vnd` | `một trăm hai mươi nghìn đồng` |
| `50%` | `năm mươi phần trăm` |
| `21` | `hai mươi mốt` |
| `15` | `mười lăm` |
| `25` | `hai mươi lăm` |
| `24` | `hai mươi tư` |
| `105` | `một trăm linh năm` |
| `1005` | `một nghìn không trăm linh năm` |
| `0912 345 678` (chuỗi 10–11 chữ số bắt đầu bằng 0) | đọc từng chữ số: `không chín một hai ba bốn năm sáu bảy tám` |
| `ngày 21/11` | `ngày hai mươi mốt tháng mười một` |
| `x2` | `nhân hai` |

- [ ] Văn bản không có chữ số trả về y nguyên.
- [ ] `normalize(normalize(s)) == normalize(s)` cho mọi ca trên.
- [ ] Test riêng chứng minh chuỗi có dấu kiểu NFD được đưa về NFC trước khi xử lý.
- [ ] Có test trong `tts.rs` chứng minh văn bản gửi cho engine VITS tiếng Việt đã qua `normalize`, còn Kokoro thì không.

**Đụng tới.** `src/crates/concat-speech/src/vi_text.rs` (mới), `tts.rs`, `lib.rs`.

**Phụ thuộc.** Không có model. Có thể làm song song với việc 1.

### 3. Phụ đề tiếng Việt chính xác hơn: Whisper large-v3-turbo và mặc định "vi" · **S**

**Mô tả.**
- Thêm model `large-v3-turbo-q5_0` (574 MB, đa ngôn ngữ) vào bảng whisper. Issue #325 đã phân tích: decoder 4 lớp, nhanh hơn `medium` nhiều.
- Sửa ghi chú "Nothing bigger than small" trong `transcribe.rs`.
- Bảng Phụ đề mở với ngôn ngữ "Tiếng Việt" khi giao diện là tiếng Việt và người dùng chưa từng chọn ngôn ngữ nào.

**Tiêu chí hoàn thành.**
- [ ] `KNOWN_MODELS` (`transcribe.rs:177`) có `id: "large-v3-turbo-q5_0"`, `approx_bytes: 574_041_195`, `sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2"`, `english_only: false`.
- [ ] `models/manifest.toml` có hàng `family = "whisper"`:
  - `file = "ggml-large-v3-turbo-q5_0.bin"`, `licence = "MIT"`.
  - `upstream` ghim commit `5359861c739e955e79d9a303bcbc70fb988958b1`.

  `python3 scripts/models.py --check` thoát mã 0.
- [ ] Test `status_lists_every_model_undownloaded_in_an_empty_data_dir` và `every_known_model_is_asked_of_the_mirror_before_upstream` qua với bảng mới.
- [ ] Có hàm thuần chọn ngôn ngữ mặc định trong `panes/captions.rs` (cạnh `language_row`, dòng 645), kèm unit test cho ba ca:
  - Giao diện `vi`, chưa nhớ gì: ra `Some("vi")`.
  - Giao diện `vi`, đã nhớ `en`: ra `Some("en")`.
  - Giao diện `en`, chưa nhớ gì: ra `None` (tự nhận diện).
- [ ] Đo bằng test `word_error_rate` có sẵn (`transcribe.rs:1532`) với `CONCAT_WER_LANGUAGE=vi CONCAT_WER_MODELS=small,large-v3-turbo-q5_0`, trên ít nhất 3 phút audio `vi_vn` của tập test Google FLEURS (CC BY 4.0).
  - Dán bảng WER và thời gian chạy (GPU Metal và CPU) vào PR.
  - **Đạt khi WER của turbo thấp hơn WER của `small`.**

**Đụng tới.**
- `src/crates/concat-speech/src/transcribe.rs`
- `models/manifest.toml`
- `src/crates/concat/src/panes/captions.rs`, `src/crates/concat/src/i18n.rs` (`current()`, dòng 284)

**Phụ thuộc.** Trọng số OpenAI là MIT; bản GGML của `ggerganov/whisper.cpp` là MIT. Mirror cần thêm 574 MB.

**Upstream.** Có issue #325, không có PR. Bộ chọn ngôn ngữ đã xong (#619, `e2b20c27`).

### 4. Font và mẫu chữ đủ dấu tiếng Việt · **S–M**

**Mô tả.**
- Thêm 3–5 font OFL có đủ dấu tiếng Việt, hợp làm phụ đề và chữ bán hàng: chữ đậm không chân, chữ tròn mềm, chữ viết tay.
  - Ứng viên: Be Vietnam Pro, Baloo 2, Lexend, Oswald, Dancing Script, Paytone One, Phudu.
  - Kiểm lại `cmap` bằng test, không tin vào tên.
- Thêm kệ "Tiếng Việt" (`language = "Vietnamese"`) gồm ít nhất 6 mẫu chữ.
- Mẫu nào có font thiếu dấu thì phải được đánh dấu, để khi giao diện là tiếng Việt, người dùng không chọn nhầm rồi nhận chữ lẫn font.

**Tiêu chí hoàn thành.**
- [ ] Có test mới, ví dụ `vietnamese_presets_draw_every_vietnamese_letter`, trong `concat/src/presets.rs` (`mod tests`, dòng 360) hoặc trong `concat-text`.
  - Với mọi mẫu dựng sẵn có `language = "Vietnamese"`, font của mẫu có glyph cho đủ 134 ký tự sau: `ăâđêôơưĂÂĐÊÔƠƯàáảãạằắẳẵặầấẩẫậèéẻẽẹềếểễệìíỉĩịòóỏõọồốổỗộờớởỡợùúủũụừứửữựỳýỷỹỵÀÁẢÃẠẰẮẲẴẶẦẤẨẪẬÈÉẺẼẸỀẾỂỄỆÌÍỈĨỊÒÓỎÕỌỒỐỔỖỘỜỚỞỠỢÙÚỦŨỤỪỨỬỮỰỲÝỶỸỴ`.
  - Kiểm bằng `ttf_parser`, crate này đã có trong `concat-text`.
- [ ] Có test trong `concat-text`: tiêu đề "Người Việt ở đây" đặt bằng từng font mới thì `casting.faces.len() == 1`, tức không mượn font khác. Dùng helper `cast` sẵn có ở dòng 558.
- [ ] Có test liệt kê mẫu Latin có font thiếu dấu. Hiện là 18 mẫu như ở phần Đã kiểm chứng. Mỗi mẫu như vậy phải mang một cờ dữ liệu, ví dụ `vietnamese = false` trong `preset.toml` hoặc tính lúc nạp. Thẻ của mẫu hiện nhãn "Thiếu dấu tiếng Việt" (khoá i18n mới) khi giao diện là `vi`.
- [ ] Font mới nằm trong `concat-text/fonts/` kèm `LICENSE-<Font>.txt`, được thêm vào `BASE_FONTS` (`concat-text/src/lib.rs:322`) và có mục trong `THIRD_PARTY_NOTICES.md`. Tổng dung lượng font thêm vào **≤ 2 MB**, ghi con số trong PR.

**Đụng tới.**
- `src/crates/concat-text/fonts/`, `src/crates/concat-text/src/lib.rs`
- `src/crates/concat/text-presets/` (thư mục mẫu mới)
- `src/crates/concat/src/presets.rs`
- `src/crates/concat/ui/workspace/media-pane.slint` (nhãn trên thẻ), locales, `THIRD_PARTY_NOTICES.md`

**Phụ thuộc.** Chỉ dùng font SIL OFL 1.1, tương thích AGPL khi nhúng. Không lấy font nào từ thư mục cài CapCut (clean room).

### 5. Đọc hàng loạt chữ và phụ đề thành giọng (lồng tiếng theo phụ đề) · **M**

**Mô tả.**
- Chọn nhiều clip chữ hoặc phụ đề, bấm "Đọc thành giọng" (menu clip và bảng Speech). Mỗi clip chữ thành một clip giọng đặt đúng lúc chữ bắt đầu, trên một làn âm thanh trống. Tất cả là một bước undo. CapCut có thao tác tương tự cho cả dải phụ đề.
- Nếu câu đọc dài hơn clip chữ, đọc lại với tốc độ cao hơn, tới trần cấu hình được (mặc định 1,3×). Vẫn dài thì để tràn và báo.
- Dùng được với mọi giọng. Giọng Việt thì qua `vi_text::normalize`.
- Đây là nền cho quy trình "kịch bản → phụ đề → lồng tiếng Việt" mà người làm video bán hàng dùng hằng ngày.

**Tiêu chí hoàn thành.**
- [ ] Hàm thuần `plan_reads(items: &[(start, duration, text)], measured: &[f64], max_rate) -> Vec<Placement { start, rate, overflow }>` có unit test cho các ca:
  - Vừa khít: `rate == 1.0`, `overflow == 0`.
  - Dài hơn 20 %: `rate ≈ 1.2`.
  - Dài hơn 60 % với `max_rate` 1,3: `rate == 1.3`, `overflow > 0`.
  - Thứ tự đầu ra bằng thứ tự đầu vào.
  - Clip chữ rỗng hoặc chỉ có khoảng trắng bị bỏ qua.
- [ ] Hủy giữa chừng thì không có lệnh nào được áp. Lô lệnh chỉ gửi một lần khi đọc xong hết, có test trạng thái.
- [ ] Lệnh gửi đi là một `Command::Batch`. Test kiểm số clip âm thanh thêm vào bằng số clip chữ không rỗng, và `start` từng clip khớp `start` của clip chữ (sai số ≤ 1 khung hình).
- [ ] WAV ghi vào thư mục `audio/` của project, như hành vi hiện tại của `Speech::speak` (`tts.rs:740`).

**Đụng tới.**
- `src/crates/concat/src/panes/read_aloud.rs` (mới; không nhét thêm vào `studio.rs`, file đã hơn 13 nghìn dòng theo audit), `panes/mod.rs`
- Móc tối thiểu vào `studio.rs`, mục menu trong `ui/primitives/context-menu.slint`, locales

**Phụ thuộc.** Việc 1 và 2, để có giá trị cho người Việt. Không thêm model. Upstream không trùng.

### 6. Mốc thời gian từng chữ và phụ đề cụm ngắn kiểu TikTok · **M**

**Mô tả.**
- Whisper trả thêm mốc thời gian từng từ: bật `set_token_timestamps(true)`, ghép token thành từ, ánh xạ qua `SpeechReel::to_source` và kẹp vào khoảng tiếng nói.
- Bảng Phụ đề có tuỳ chọn "Cụm ngắn": mỗi phụ đề tối đa N từ (mặc định 4) trên một dòng.
- Không đổi định dạng tài liệu: mốc từng chữ chỉ dùng để dựng clip và keyframe, không lưu vào `concat.json`.

**Tiêu chí hoàn thành.**
- [ ] `transcribe::Segment` có thêm `words: Vec<Word { start, end, text }>` với `#[serde(default, skip_serializing_if = "Vec::is_empty")]`.
- [ ] Hàm thuần `words_from_tokens` có unit test:
  - Token `[" Xin"," ch","ào"," các"," bạn",","]` cho ra `["Xin","chào","các","bạn,"]`.
  - Thời gian tăng dần, mỗi từ có `end > start`.
  - Dấu câu dính vào từ trước.
  - Token đặc biệt (`[_BEG_]`, timestamp) bị bỏ.
- [ ] Khi không có dữ liệu token, dùng phương án dự phòng chia thời gian theo số ký tự. Có test: tổng khoảng các từ phủ đúng `[start, end]` của segment.
- [ ] Hàm thuần `chunk_words(words, max_words, max_chars)` có unit test:
  - Không cụm nào vượt giới hạn.
  - Cụm bắt đầu ở `start` của từ đầu và kết thúc ở `end` của từ cuối.
  - Các cụm không chồng nhau, phủ mọi từ theo đúng thứ tự.
- [ ] Test `a_caption_starts_and_ends_with_the_speech_it_covers` và các test canh giờ VAD hiện có vẫn qua.

**Đụng tới.** `src/crates/concat-speech/src/transcribe.rs`; `src/crates/concat/src/panes/captions.rs`; `ui/dialogs/captions.slint`; locales.

**Phụ thuộc.** API `whisper-rs` 0.16 đã có `set_token_timestamps` và `token_data`.

**Upstream.** Trùng một phần PR #460, vốn chỉ chia theo tỉ lệ ký tự. **Hỏi trên #460 trước.**

### 7. Hiệu ứng chữ theo từng chữ: tô sáng karaoke, hiện dần · **M**

**Đã làm (2026-11-27).** Khác kế hoạch ở ba chỗ, ghi lại để khỏi đọc nhầm phần dưới:
- `RevealMap` giờ đánh số chữ từ 1 (0 là không có chữ), không còn thứ tự chuẩn hoá 0..1. Shader đọc bằng `reveal_word()`; `reveal_order()` vẫn còn cho gói cũ. Nhờ số chữ, gói chỉ cần biết "đang tới chữ thứ mấy" mà không cần biết câu có bao nhiêu chữ.
- Khung mỗi chữ (`concat_text::WordRect`) giờ ôm cả phần mực của dòng: dấu chồng trên chữ hoa ("Ẫ" nhô quá đường ascent), viền, bóng; ngang thì kéo tới giữa khoảng trống với chữ bên cạnh. Khung cũ chỉ bằng ô dòng, nên dấu mũ, dấu ngã không được tô và chữ chưa hiện vẫn lộ dấu.
- Hiệu ứng đi theo `CaptionCue.effects` của `PlaceCaptions` (cả bảng Phụ đề lẫn `captions_add` của Trợ lý), không thêm vào `AddTextClip` (40 chỗ tạo). Câu bị cắt ngắn vì chạm câu sau thì keyframe giữ đúng thời điểm (`rewindow_keys`).
- `concat-cli check` từ chối mọi gói `concat.*` (kể cả `concat.duotone`) vì tên dành cho gói đi kèm app; bản chép sang `pao.*` báo `ok`. Fixture của gói đi kèm do test `concat-effects` và `concat-render` kiểm.
- `progress_keys` cho số key bằng số từ cộng một: mốc cuối ở cuối câu, để lượt của chữ cuối kéo tới hết câu.
- Sửa chữ của phụ đề sau khi đặt (sửa chính tả, thêm hoặc bớt từ): mốc từng chữ đi theo chữ nó đánh dấu (`word_look::renumber_words`, khớp chữ cũ/mới theo LCS, ở lệnh `UpdateClip` nên đúng cho mọi đường sửa: bảng Chữ, Trợ lý, API).
- Gói hiện dần mang id `concat.word-appear` (id cũ `concat.word-reveal` là của một gói upstream đã gỡ từ 0.2.5).
- **Giới hạn đã biết** (đợt soát lỗi xác nhận, chưa sửa vì hiếm gặp):
  - Chữ bị lật ngang: hiệu ứng đọc bản đồ chữ chưa lật, nên chữ sáng bị lệch.
  - Đọc theo nhịp (`pace` > 0, khi tự áp gói không qua bảng Phụ đề) bắt đầu lại ở nửa sau của clip bị cắt và trong đoạn chuyển cảnh. Phụ đề do bảng Phụ đề đặt dùng keyframe nên không bị.
  - Tiêu đề có nền, rất nhiều dòng, xuất 4K: vòng dò nền dò tối đa 4096 dòng.

**Mô tả.**
- Viết 2–3 gói hiệu ứng dữ liệu dùng `reveal_order()` sẵn có: `concat.word-highlight` (đổi màu hoặc phóng to chữ đang đọc) và `concat.word-appear` (chữ hiện dần), tuỳ chọn thêm `concat.word-pop`.
- `AddTextClip` nhận thêm trường tuỳ chọn `effects`, để một lô phụ đề mang theo gói và keyframe `progress` ngay trong một lệnh. Hiện lô không biết id clip vừa tạo; xem chú thích ở `commands/mod.rs:366-368`.
- Bảng Phụ đề có kiểu "Tô sáng từng chữ": keyframe `progress` đặt tại lúc bắt đầu của từng từ, lấy từ việc 6.

**Tiêu chí hoàn thành.**
- [ ] Mỗi gói mới có `effect.toml`, `effect.wgsl` và `fixtures.toml`. `cargo run -p concat-cli -- check src/crates/concat-effects/packages/concat.word-highlight` (và các gói còn lại) báo sạch. `cargo test -p concat-effects --features gpu` qua.
- [ ] Sửa chỗ nhập nhằng của `RevealMap`. Hiện chữ đầu tiên và vùng không có chữ cùng mang giá trị 0 (`concat-core/src/shader.rs:222-243`), nên nền chữ (plate) bị coi như chữ thứ nhất.
  - Test trong `concat-core`: điểm ảnh ngoài mọi ô chữ đọc ra "không phải chữ", khác với chữ thứ nhất.
  - Gói nào đang dùng bản đồ thứ tự chữ vẫn qua fixtures. Hiện chưa gói nào dùng.
- [ ] Test GPU: tiêu đề "Một hai ba" có nền và gói `word-highlight`, kết xuất ở thời điểm nằm trong từ thứ hai.
  - Điểm ảnh của từ 2 mang màu tô sáng.
  - Từ 1 và từ 3 giữ màu gốc.
  - Điểm ảnh nền không đổi. Sai số kênh ≤ 2/255.
  - Ảnh khi xuất file giống ảnh trên preview, đo bằng harness có sẵn trong `concat-export`.
- [ ] `concat-project`: `AddTextClip { effects: Some(vec![...]) }` cho ra clip có `video_effects` đúng như đầu vào. JSON cũ không có trường này vẫn đọc được (test serde). Schema MCP tự có trường mới, kiểm bằng `tools/list` của `concat --mcp` hoặc test schema của `concat-mcp`.
- [ ] Hàm thuần `progress_keys(words, clip_start, clip_duration)` có unit test: `at` nằm trong `0..=1` và tăng dần, key đầu ở `at = 0`, số key bằng số từ.

**Đụng tới.**
- `src/crates/concat-effects/packages/concat.word-*/` (mới), `src/crates/concat-core/src/shader.rs`, `src/crates/concat-text/src/lib.rs` (nếu đổi cách bake)
- `src/crates/concat-project/src/commands/mod.rs` và `commands/clips.rs`
- `src/crates/concat/src/panes/captions.rs`, `ui/dialogs/captions.slint`

**Phụ thuộc.** Việc 6, để có mốc từng chữ. Không cần model.

**Upstream.** Trùng phạm vi karaoke của PR #460 và issue #435, #369. **Hỏi trên #460 trước.** Cách làm ở đây dùng hạ tầng `RevealMap` có sẵn của owner và không thêm trường vào tài liệu.

### 8. Tự cắt khoảng lặng (jump cut) bằng Silero VAD đã đóng gói · **M–L**

**Mô tả.**
- Trên một clip có tiếng (menu clip, mục "Xoá khoảng lặng…"), tìm các đoạn có tiếng nói bằng Silero (đã nằm sẵn trong binary). Gộp các khoảng lặng ngắn hơn ngưỡng (mặc định 0,4 s), chừa đệm (mặc định 0,1 s), rồi thay clip bằng các clip con và kéo liền lại (ripple).
- Một lệnh mới trong `concat-project`, để cửa sổ, API và MCP dùng chung.
- Rất hợp video nói vào camera để bán hàng hay review.

**Tiêu chí hoàn thành.**
- [ ] `concat-speech` có hàm công khai, ví dụ `pub fn speech_spans_of(dirs, path, audio_stream, source_start, window) -> Result<Vec<(f64,f64)>, String>`, dựa trên `speech_spans` (`transcribe.rs:374`).
  - Test không bị `ignore`: 10 s toàn số 0 cho ra danh sách rỗng.
  - Test với một file WAV tiếng nói ngắn có nguồn CC0 hoặc public domain (ví dụ LibriVox), chèn 2 s im lặng ở giữa, đặt trong `concat-speech/tests/fixtures/` (≤ 500 KB): khoảng im lặng chèn vào nằm ngoài mọi đoạn trả về (sai số ±0,3 s).
- [ ] Hàm thuần `keep_spans(speech, window, min_silence, pad)` có unit test:
  - Gộp được khoảng lặng ngắn hơn `min_silence`.
  - Có đệm hai đầu và kẹp trong khoảng của clip.
  - Bỏ đoạn ngắn hơn 0,1 s.
  - **Không có tiếng nói thì giữ nguyên cả clip** (không phá clip).
- [ ] Lệnh mới `Command::KeepSpans { clip_id, spans /* giây nguồn */, ripple }` có test trong `concat-project`:
  1. Clip 10 s, spans `[(1,3),(5,9)]`, ripple: ra hai clip dài 2 s và 4 s, đặt ở 0 s và 2 s, `source_start` 1 và 5.
  2. Clip tốc độ 2×: thời lượng trên timeline giảm một nửa.
  3. Hiệu ứng, keyframe, mặt nạ, âm lượng được chép sang clip con, như test `a_matched_clip_takes_everything_but_its_place` ở `lib.rs:749`.
  4. Undo khôi phục đúng tài liệu ban đầu (so sánh bằng `==`).
  5. Id lạ thì không làm gì.
  6. Spans ngoài khoảng của clip bị từ chối.
  7. Các làn khác giữ nguyên khi không bật linkage.
- [ ] Gửi lệnh qua `cargo run -p concat-cli -- api` (`edit.apply` với `{"op":"keepSpans",…}`) trên một project thử thì nhận được phản hồi thành công. Xuất ra thì hình và tiếng vẫn khớp, theo kiểu test ở `concat-host/tests/export.rs`.
- [ ] Giao diện có hai thanh trượt (ngưỡng lặng, đệm), một bước undo. `cargo check -p concat` qua.

**Đụng tới.**
- `src/crates/concat-speech/src/transcribe.rs` (hoặc `vad.rs` mới)
- `src/crates/concat-project/src/commands/{mod.rs,clips.rs}`
- `src/crates/concat/src/panes/silence.rs` (mới), menu clip, locales; có thể cả `concat-host/tests/export.rs`

**Phụ thuộc.** Silero VAD (MIT) đã nằm trong repo, không phải tải. Audit có ghi lỗi Silero chưa hủy được giữa chừng; nên làm cùng.

**Upstream.** Trùng phần "auto-cut silence remover" của PR #460, vốn dùng ngưỡng năng lượng, không dùng VAD. **Hỏi trên #460 trước.**

---

## Để sau

- **Khớp nhịp nhạc:** dò beat, hiện marker trên clip nhạc, cắt hoặc bám clip theo nhịp (#252, #510, #593). Không cần model, nhưng chạm timeline, nơi owner đang sửa nhiều. PR #460 có bám beat. **L**
- **Dịch phụ đề Trung/Anh sang Việt, offline:** dùng `facebook/m2m100_418M` (MIT) hoặc `Helsinki-NLP/opus-mt-zh-vi` (Apache-2.0) qua `ort` có sẵn (#204, #504). Rất hợp video hàng Trung Quốc làm affiliate. Nên xếp đầu Đợt 2. **L**
- **Giọng Việt thứ hai trở đi** (nam, miền Nam): VieNeu-TTS có trọng số Apache-2.0, nhưng bộ dữ liệu `VieNeu-TTS-1000h` bị khoá, phải hỏi. Model là Qwen GGUF cộng NeuCodec, cần thêm llama.cpp hoặc `ort`. Cách khác: huấn luyện Piper từ đầu trên dữ liệu CC BY. **L**
- **PhoWhisper (VinAI, BSD-3-Clause)** cho phụ đề tiếng Việt: cần xét dữ liệu huấn luyện (có VIVOS, CC BY-NC-SA) và tự chuyển sang GGML trên mirror, không dùng bản chuyển của người lạ.
- ~~**Tự canh khung 9:16 theo chủ thể**~~: xong (việc 19).
- ~~**Hoạt ảnh vào/ra/lặp**~~: xong (việc 12).
- ~~**Tự giảm nhạc nền khi có giọng**~~: xong (việc 11).
- ~~**Tự tô màu từ khoá**~~ trong phụ đề: xong (việc 14).
- **Xoá từ đệm** ("ờ", "à", "ừm") và chỉnh sửa theo bản ghi chữ. Làm sau việc 6 và 8.
- **Thư viện nhạc và âm thanh:** lấp `concatapp/assets/audio/manifest.json` (đang 404) bằng tài sản CC0. Việc tuyển nội dung, cần quyền ghi repo `concatapp/assets`.
- **Sticker:** emoji, mũi tên, tự vẽ hoặc CC0 (#293). Không lấy của CapCut. Nhãn "SALE", "FREESHIP" đã có dạng mẫu chữ (việc 15).
- ~~**Mẫu dựng (template)** trong giao diện~~: xong, 4 mẫu 9:16 bán hàng đi kèm app (việc 18).
- **Chuyển cảnh mới:** chờ owner xong #621.
- **Che mờ vùng có bám đối tượng** (mờ, khảm, che số điện thoại, logo): trước hết kiểm lớp hiệu ứng có mặt nạ có giới hạn vùng không; bám đối tượng (motion tracking) chưa ai làm, vì PR #157 đã đóng mà không merge. **L**
- **Tách giọng khỏi nhạc** (#120): cần model, xét giấy phép.
- **Phụ đề nhiều clip một lần** (#459). Công cụ MCP cho phụ đề và TTS (#599) đã xong (việc 10, 16).
- ~~**Khung an toàn TikTok/Reels**~~: xong (việc 13).
- ~~**Preset xuất TikTok/Reels/Shorts** và nhớ thư mục xuất~~: xong (việc 13).
- ~~**Dịch nốt chuỗi `vi.json`** còn tiếng Anh~~: xong (việc 17); còn 9 dòng giữ tiếng Anh có chủ ý (tên riêng, đơn vị).
- **Slow-mo mượt** bằng optical flow (#547, #644); hiệu ứng rung (#555).
- **Làm đẹp mặt và đổi ánh sáng** (retouch, relight): cần model, xét giấy phép.
- **Nhập project CapCut:** để PR #508. Chỉ được đọc JSON để biết cấu trúc, không nạp tài sản của CapCut.
- **Không làm:** đăng thẳng lên TikTok (trái nguyên tắc local-first); AI avatar, kịch bản thành video, video dài thành shorts (CapCut làm trên cloud, ngoài tầm gần).
