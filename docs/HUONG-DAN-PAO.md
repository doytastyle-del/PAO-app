# Hướng dẫn dùng PAO

<img src="../assets/brand/pao-logo.png" alt="PAO" width="160">

PAO là trình dựng video tiếng Việt cho người làm video ngắn TikTok, Reels và Shorts để bán hàng, xây dựng trên Concat (phần mềm tự do, giấy phép AGPL-3.0). Tài liệu này nói những gì PAO thêm vào; phần còn lại như cắt ghép, hiệu ứng hay xuất video dùng như bình thường.

## Trợ lý Claude trong app

Bấm ⌘J để mở khung chat. Trợ lý chạy bằng Claude Code trên máy, dùng gói Claude anh đang có, không cần API key. Trợ lý sửa thẳng dự án đang mở. Mỗi lần nó sửa là một bước hoàn tác, nên bấm ⌘Z là quay lại được.

- **Đăng nhập, đăng xuất:** ngay trong khung chat, dưới dòng trạng thái, có dòng tài khoản cho biết đang đăng nhập bằng email nào, gói gì, kèm nút **Đăng xuất**, hoặc nút **Đăng nhập** khi chưa đăng nhập. Phần này cũng có trong Cài đặt › Tự động hóa, mục **Tài khoản Claude**. Bấm **Đăng nhập** là trang của Anthropic mở trong trình duyệt; anh đồng ý xong là PAO tự nhận. Nếu trang hiện mã thay vì tự quay lại, dán mã vào ô hiện ra bên dưới rồi bấm **Gửi mã**. Bấm **Đăng xuất** thì cuộc chat đang chạy dừng lại. Khi Trợ lý báo chưa đăng nhập, thẻ báo cũng có nút **Đăng nhập**; đăng nhập xong Trợ lý tự chạy lại. Luôn đăng nhập bằng gói Claude (Pro, Max), không dùng API key.
- **Chọn model:** Claude Opus 5.5 (mặc định), Claude Sonnet 5.5, Claude Haiku 5.5, Claude Fable 5.2, mặc định theo gói Claude, hoặc gõ ID tuỳ ý. Chọn bản nào thì chạy đúng bản đó.
- **Việc trợ lý làm được:** cắt, ghép, thêm chữ, thêm hiệu ứng, tự xoá khoảng lặng, tự giảm nhạc khi có giọng, thêm hoạt ảnh vào/ra/lặp, tự canh khung theo người, xuất video.
- **Xuất video:** trợ lý xuất vào thư mục anh đã chọn ở bảng Xuất (nút chọn thư mục), giống khi anh tự bấm Xuất; chưa chọn thì vào thư mục exports trong dự án. Đang chat mà anh chọn thư mục khác thì từ lần xuất sau trợ lý dùng thư mục mới.
- **Lịch sử chat theo dự án:** mỗi dự án tự lưu cuộc trò chuyện với trợ lý vào file `claude-chat.json` trong thư mục dự án. Đóng khung chat, mở dự án khác hay tắt app rồi mở lại dự án đó thì các tin cũ hiện lại, và trợ lý nhớ các tin gần nhất nên làm tiếp được. Đổi model thì cuộc trò chuyện vẫn tiếp tục. Bấm **Cuộc trò chuyện mới** là xoá lịch sử chat của dự án đó để bắt đầu lại.
- **Chép chữ trong khung chat:** bôi đen chữ rồi bấm ⌘C, hoặc rê chuột vào câu trả lời của trợ lý và bấm **Sao chép** để chép cả câu.
- **Làm phụ đề từ giọng nói:** nhờ trợ lý "làm phụ đề karaoke cho clip này". Trợ lý nghe clip bằng Whisper (tiếng Việt trong cửa sổ tiếng Việt), tự sửa những chỗ nghe nhầm như tên hãng, giá, số điện thoại, rồi đặt phụ đề với hiệu ứng chữ anh muốn. Nhờ thêm "tô màu từ khoá" thì giá và từ bán hàng cũng được tô.
- **Lồng tiếng:** nhờ trợ lý "đọc các phụ đề này thành giọng" hoặc "đọc kịch bản này từ giây thứ 2". Trợ lý đọc bằng giọng tiếng Việt đã tải trong Cài đặt › Lời đọc, đặt mỗi câu đúng chỗ, cả loạt là một bước hoàn tác. Chưa tải giọng tiếng Việt thì trợ lý báo cần tải.
- **Hiệu ứng âm thanh và nhạc nền:** nhờ trợ lý "thêm tiếng vút ở mỗi chỗ chuyển cảnh", "thêm tiếng ting ting lúc hiện giá" hoặc "thêm nhạc nền sôi động cho cả video". Trợ lý chọn trong kho âm thanh có sẵn của app, đặt đúng chỗ; mỗi âm thanh là một bước hoàn tác.

## Mẫu có sẵn

Trong thư viện, mở trang **Mẫu**. Kệ **Mẫu có sẵn** có bốn mẫu video bán hàng 9:16 đi kèm app: *Flash sale*, *Giới thiệu sản phẩm*, *Review nhanh* và *Đập hộp*. Mỗi mẫu ghi số clip cần và độ dài.

Bấm **Dùng mẫu**, rồi chọn các clip của anh theo thứ tự mẫu gợi ý. App tạo ngay một dự án mới: clip vào đúng chỗ, có sẵn chữ và hiệu ứng, chỉ việc sửa chữ rồi xuất video. Chọn ít clip hơn mẫu cần thì có clip được dùng lại.

## Phụ đề

Mở bảng **Phụ đề** từ thanh công cụ, hoặc chuột phải vào một clip có tiếng.

- **Nhận giọng:** dùng Whisper large-v3-turbo, mặc định là tiếng Việt. Mốc thời gian lấy theo từng từ.
- **Độ dài:** Cả câu, Cụm ngắn (mặc định, kiểu TikTok, tối đa 4 từ) hoặc Từng từ.
- **Hiệu ứng chữ:**
  - *Tô sáng chữ đang đọc:* chữ đang được đọc đổi sang màu riêng.
  - *Karaoke:* các chữ đã đọc lần lượt đổi màu.
  - *Hộp màu sau chữ đang đọc:* hiện một hộp màu phía sau chữ đang đọc.
  - *Hiện dần từng chữ:* chữ hiện ra đúng lúc được đọc.

  Màu tô được chọn tự động: khác màu chữ, đọc rõ trên nền (plate), và chỉ tô phần ruột chữ, giữ nguyên viền. Đổi kiểu chữ cho cả làn phụ đề thì màu tô cũng tự chọn lại, trừ khi anh đã tự đặt màu riêng. Sửa chính tả trong phụ đề sau khi tạo thì phần tô sáng vẫn đi đúng chữ.
- **Tô màu từ khóa bán hàng:** bật công tắc này thì các từ như giảm giá, freeship, mua ngay, chính hãng, cùng giá tiền và phần trăm (199k, 1.290.000đ, 50%, x2) được tô một màu riêng hợp với kiểu chữ. Cụm từ bị Độ dài cắt sang hai phụ đề, hoặc bị kịch bản tự ngắt dòng, vẫn được tô cả hai phần. Cụm nằm ở hai dòng SRT khác nhau, hai câu nói khác nhau, hay hai bên chỗ anh tự xuống dòng thì không. Số điện thoại không bị tô.
- **Nguồn phụ đề khác:** gõ kịch bản tay hoặc nhập tệp SRT. Hai cách này cũng có Hiệu ứng chữ và Tô màu từ khóa, thời gian chia theo độ dài từng chữ.

Hiệu ứng chữ còn nằm trong mục **Hiệu ứng › Chữ**: *Tô sáng từng chữ* và *Hiện từng chữ*. Áp tay lên một tiêu đề thì chữ chạy theo nhịp đều, mặc định 3 chữ mỗi giây.

## Giọng đọc tiếng Việt

- **Giọng có sẵn:** Piper (mặc định) và Mimic 3, chạy hoàn toàn trên máy. Giấy phép của từng giọng ghi trong phần Cài đặt.
- **Chuẩn hoá văn bản:** giá, phần trăm, số điện thoại và ngày tháng được đọc đúng kiểu nói của người bán hàng, ví dụ "199k" đọc thành "một trăm chín mươi chín nghìn".
- **Đọc thành giọng:** chọn các tiêu đề hoặc phụ đề rồi chuột phải › **Đọc thành giọng**. Mỗi câu được đọc đúng chỗ nó bắt đầu, dài quá thì tự đọc nhanh hơn, tối đa 1,3 lần. Cả loạt là một bước hoàn tác.

## Giọng đọc tiếng Mông Cổ

- **Giọng có sẵn: Orpheus (Bataa, giọng nam).** Chạy hoàn toàn trên máy bằng llama.cpp đi kèm PAO.app, đọc rõ nhất trong các giọng đã thử (máy nghe chỉ sai khoảng 6% ký tự). Một đoạn 17 giây đọc mất khoảng 40 giây. Cần macOS 13.3 trở lên.
- **Giấy phép:** tác giả ghi Apache-2.0, nhưng mô hình được dạy bằng giọng ElevenLabs tổng hợp, nên kiểm tra kỹ trước khi dùng cho video bán hàng.
- **Cài đặt:** mô hình nặng khoảng 3,6 GB và chưa có chỗ để tải về. Chép thư mục `orpheus-mn-q8` từ máy đã có (hoặc từ `mo-hinh/tts-models` trong thư mục bàn giao) vào thư mục `tts-models` trong thư mục dữ liệu của PAO. Cài đặt › Lời đọc sẽ hiện "Tiếng Mông Cổ · Orpheus (Bataa)" là đã sẵn sàng.
- **Dùng:** chọn mô hình Tiếng Mông Cổ trong bảng Đọc thành giọng, hoặc nhờ trợ lý "đọc kịch bản này bằng giọng Mông Cổ".
- **Chữ số:** giá, phần trăm và số tự đổi thành chữ tiếng Mông Cổ, ví dụ "50000₮" đọc thành "тавин мянган төгрөг".
- **Giọng nữ và nam qua mạng: ElevenLabs.** Trong tài khoản ElevenLabs, vào Developers › API keys, tạo khoá (bắt đầu bằng `sk_`) rồi dán vào Cài đặt › Lời đọc › Khoá API ElevenLabs. Sau đó chọn "Tiếng Mông Cổ · ElevenLabs (qua mạng)" trong bảng Đọc thành giọng, giọng nữ Sarah hoặc giọng nam George, hoặc nhờ trợ lý đọc bằng ElevenLabs. Đọc bằng mô hình Eleven v4. Cần mạng; chữ cần đọc được gửi tới ElevenLabs và trừ vào số ký tự của tài khoản. Muốn dùng âm thanh để bán hàng thì tài khoản phải là gói trả phí (gói miễn phí không được dùng thương mại).

## Âm thanh

- **Chọn clip:** nhấp vào clip chỉ chọn clip đó, đầu phát đứng yên. Muốn dời đầu phát thì nhấp lên thước thời gian hoặc chỗ trống trên dòng thời gian. Có thể tắt việc nhấp chỗ trống trong Cài đặt › **Nhấp vào chỗ trống di chuyển đầu phát**.
- **Kho âm thanh có sẵn:** trong thư viện, mở trang **Âm thanh**, kệ **Âm thanh có sẵn** chia theo nhóm: Tiếng vút (chuyển cảnh), Va chạm, Dâng trào, Tiếng bật (chữ, sticker hiện ra), Chuông & ting ting (giá, tiền), Vui nhộn, Âm thanh môi trường và Nhạc nền. Nhấp vào một âm thanh để nghe thử, nhấn **+** để thêm tại đầu phát, hoặc kéo thả vào dòng thời gian. Âm thanh đi kèm app, không cần mạng, và đều miễn phí bản quyền (CC0): dùng cho video bán hàng thoải mái, không phải ghi nguồn.
- **Kho nhạc:** cũng trong trang **Âm thanh**, 74 bài nhạc không lời, vui, hợp làm nhạc nền video bán hàng, chia theo nhóm Vui tươi, Tinh nghịch, Điện tử, Sôi động. Dùng như kho âm thanh: nhấp để nghe, **+** để thêm, hoặc kéo vào dòng thời gian. Lần đầu nghe hay thêm một bài, app tải bài đó từ GitHub (vài giây, thẻ hiện tiến độ) rồi giữ lại trên máy. Nhạc lấy từ FreePD, miễn phí bản quyền (CC0): dùng thương mại thoải mái, không phải ghi nguồn. Trợ lý Claude cũng chọn được nhạc trong kho này, ví dụ "thêm nhạc nền vui tươi cho cả video".
- **Âm thanh của tôi:** nhập tệp âm thanh của anh một lần, sau đó dùng được ở mọi dự án.
- **Xoá khoảng lặng:** vào Thuộc tính › Âm thanh của một clip có tiếng. App dò giọng nói rồi cắt bỏ các đoạn im lặng và kéo liền lại.
- **Tự giảm nhạc khi có giọng:** chuột phải vào clip nhạc. Nhạc tự nhỏ xuống còn khoảng -12 dB ở những chỗ có người nói, rồi to lại sau đó. Nếu clip đã có keyframe âm lượng anh tự đặt, như fade-in, thì vẫn giữ nguyên.

## Chữ và nhãn

- **Kệ "Tiếng Việt"** trong trang Chữ: các mẫu chữ dùng font đủ dấu.
- **Kệ "Nhãn bán hàng":** SALE, -50%, GIẢM GIÁ, GIÁ SỐC, 199K, giá cũ gạch ngang, FREESHIP, MUA NGAY, CHỈ HÔM NAY và các nhãn khác.
- **Hiệu ứng, bộ lọc, chuyển cảnh mang tên tiếng Việt.** Ô tìm kiếm gõ không dấu cũng ra: gõ "mo" ra "Làm mờ", gõ tiếng Anh cũng được.

## Xuất video

- **Preset TikTok / Reels / Shorts:** chọn ngay đầu nhóm Output trong bảng Xuất. Video ra cỡ 1080×1920, giữ nhịp khung hình của timeline, nén H.264 khoảng 10 Mbps, tiếng AAC. Như vậy app đăng lên nén lại lần nữa vẫn còn đẹp, mà một phút video chỉ khoảng 75 MB. Có thêm preset YouTube 16:9. Preset không hợp với khung hình của timeline thì hiện mờ, và app ghi rõ lý do.
- **Nhớ thư mục xuất:** thư mục anh chọn lần trước sẽ là nơi lưu mặc định cho các lần xuất sau, kể cả sau khi mở lại app.

## Tự canh khung theo người

Quay ngang 16:9 mà đăng dọc 9:16: chuột phải vào clip video trên timeline dọc › **Tự canh khung theo người**. App phóng clip cho kín chiều cao khung, tìm người trong clip vài lần mỗi giây, rồi đặt keyframe vị trí ngang để khung lướt theo người, không giật và không lộ mép. Việc tìm người chạy trên máy bằng model có sẵn trong app, không tải gì thêm.

Cả việc là một bước hoàn tác. Muốn bỏ thì chuột phải › **Bỏ canh khung**. Clip đang xoay, hoặc đã có keyframe tỷ lệ, vị trí dọc hay kéo giãn, thì không canh được: bỏ các keyframe đó trước.

## Vùng an toàn TikTok/Reels

Với timeline 9:16, bấm nút vùng an toàn trên khung xem trước. App tô mờ những chỗ giao diện TikTok/Reels che mất: cột nút bên phải, dải chú thích phía dưới, thanh trên cùng. Chữ và sản phẩm nên đặt trong khung an toàn còn lại.

## Hoạt ảnh

Trong phần Thuộc tính của clip, mục **Hoạt ảnh** có ba trang: Vào, Ra và Lặp. Một số kiểu có sẵn: Hiện dần, Trượt từ phải, Trượt từ trái, Phóng to, Xoay vào, Nhịp đập, Bồng bềnh, Nhấp nháy.

## Giao diện tiếng Việt

Toàn bộ chữ trên giao diện là tiếng Việt, kể cả thông báo, lỗi và lý do một thao tác không làm được. Lỗi do bộ phận xử lý bên dưới báo ra (FFmpeg, ổ đĩa, model) cũng được dịch: thay vì "permission denied", anh đọc thấy "không có quyền truy cập". Những chữ giữ tiếng Anh là có chủ ý: đơn vị (px, fps, dB), tên định dạng (H.264, ProRes), tên thương hiệu và tên các mẫu chữ.

## Riêng tư

PAO không gửi gì về máy chủ của Concat: không kiểm tra cập nhật, không tải thư viện âm thanh online (kho âm thanh có sẵn nằm ngay trong app), không gửi dữ liệu dùng app. Giọng đọc, nhận giọng, dò khoảng lặng và tách người đều chạy trên máy. Mạng chỉ dùng khi anh tự tải model (từ trang của bên phát hành model), khi tải một bài trong Kho nhạc lần đầu (từ GitHub, kho nhạc FreePD), khi Trợ lý Claude gọi tới Claude, và khi anh chọn giọng ElevenLabs (chữ cần đọc được gửi tới ElevenLabs). Khoá ElevenLabs lưu trong tệp cài đặt của PAO trên máy, không ghi vào nhật ký.
