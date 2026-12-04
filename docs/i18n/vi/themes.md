---
title: Themes - Zode
description: Zode ships two built-in themes, Zode Dark and Zode Light. Choose between them, or let the system appearance decide.
---

# Giao diện (Theme)

Zode có hai giao diện (theme), cả hai đều dựng sẵn: **Zode Dark** và **Zode Light**. Không có bộ chọn giao diện, và Zode không nạp giao diện từ extension hay từ thư mục themes.

## Chọn giao diện

Mở file cài đặt từ bảng lệnh (command palette) bằng {#action zode::OpenSettingsFile} (phím tắt {#kb zode::OpenSettingsFile}) rồi đặt `mode`:

```json [settings]
{
  "theme": {
    "mode": "system",
    "light": "Zode Light",
    "dark": "Zode Dark"
  }
}
```

| `mode`     | Giao diện được dùng                          |
| ---------- | -------------------------------------------- |
| `"system"` | Theo chế độ sáng/tối của hệ thống (mặc định) |
| `"light"`  | Giao diện `light`, tức Zode Light            |
| `"dark"`   | Giao diện `dark`, tức Zode Dark              |

Bạn cũng có thể đặt `theme` thành một tên duy nhất, `"Zode Dark"` hoặc `"Zode Light"`. Tên khác sẽ chuyển về giao diện khớp với chế độ sáng/tối hiện tại.

### Đổi chế độ giao diện bằng bàn phím

Dùng {#kb theme::ToggleMode} để chuyển giữa sáng và tối. Phím này chỉ đổi `theme.mode` trong file cài đặt.

## Ghi đè màu không còn tác dụng

`theme_overrides` và `experimental.theme_overrides` không còn đổi màu nào nữa. Zode vẫn đọc chúng để file cài đặt cũ nạp được, nhưng hai giao diện trông như nhau dù chúng chứa gì.

Chỉ một trường trong đó còn tác dụng: `background.appearance` (`"opaque"`, `"transparent"` hoặc `"blurred"`), quyết định cách vẽ nền cửa sổ. Mục đặt dưới tên giao diện đang dùng, ví dụ `"theme_overrides": { "Zode Dark": { "background.appearance": "blurred" } }`, được ưu tiên hơn `experimental.theme_overrides`.

Các hiệu ứng cửa sổ áp lên trên đó: [`window_opacity`](./reference/all-settings.md), `window_vibrancy`, `window_vibrancy_opacity` và `window_background_image`. Xem [Tất cả cài đặt](./reference/all-settings.md).

## Tên giao diện cũ được đổi tên

Khi Zode khởi động với file cài đặt viết cho bản cũ, nó tự đổi tên giao diện trong đó: "Dark 2026" thành "Zode Dark" và "Light 2026" thành "Zode Light". Tên khác thành giao diện Zode của ô nó đang nằm (`light` hoặc `dark`), hoặc, với tên đứng riêng, giao diện mà tên gợi ý. Tên đứng riêng không gợi ý gì thì bị bỏ, và mặc định được áp dụng.

## Quay về mặc định

Để bỏ mọi thay đổi bạn đã làm trong cài đặt, chạy `zode::ResetAllSettings` từ bảng lệnh, hoặc bấm nút **Reset All Settings** trong cửa sổ Settings. Xem [Cấu hình Zode](./configuring-zode.md#reset-all-settings).

## Liên quan

- [Giao diện biểu tượng](./icon-themes.md) — bộ Zode Icons đổi theo giao diện
- [Giao diện](./appearance.md) — font, mật độ và các cài đặt hiển thị khác
