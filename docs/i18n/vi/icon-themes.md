---
title: Icon Themes
description: "Zode's file and folder icons are the built-in Zode Icons, tinted by file type, and cannot be changed."
---

# Bộ biểu tượng (Icon Theme)

Zode đi kèm một bộ biểu tượng duy nhất, Zode Icons — bộ nét mảnh, tô màu theo loại file. Bộ này có hai bản, tối và sáng; bản khớp với giao diện đang dùng (Zode Dark hoặc Zode Light) được hiển thị, và đổi ngay khi giao diện hoặc chế độ của nó thay đổi. Zode không cho chọn bộ biểu tượng khác. Không có Icon Theme Selector, và không bộ biểu tượng nào khác có hiệu lực, dù được ghi trong cài đặt hay do extension cung cấp.

Việc khớp tên file và thư mục với biểu tượng không phân biệt hoa thường, nên các tên như `Dockerfile`, `README.MD` hay `.PNG` vẫn ra đúng biểu tượng.

## Cài đặt `icon_theme`

Cài đặt `icon_theme` vẫn còn trong schema cài đặt — kể cả dạng object cho biến thể sáng/tối — vì cơ chế cài đặt luôn phân giải nó và thiếu khoá sẽ làm ứng dụng panic lúc khởi động. Tên nào bạn ghi ở đây cũng không ảnh hưởng đến biểu tượng được vẽ:

```json [settings]
{
  "icon_theme": "Zode Icons"
}
```

Đây là giá trị mặc định đi kèm. Ghi tên khác, hoặc dạng object `{ "mode", "light", "dark" }`, không làm đổi biểu tượng hiển thị.

## Giá trị cũ được ghi lại

Khi Zode khởi động với file cài đặt viết cho bản cũ, nó ghi lại mọi giá trị `icon_theme`, ở cả hai ô của dạng object, thành `"Zode Icons"`.

## Extension

Bộ biểu tượng từ extension không được nạp; xem [Phát triển bộ biểu tượng](./extensions/icon-themes.md).
