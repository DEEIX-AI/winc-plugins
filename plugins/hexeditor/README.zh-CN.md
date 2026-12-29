# Hex Editor

[English](README.md) · 简体中文

在 Winc 中以偏移、十六进制与 ASCII 三栏视图就地编辑二进制文件。

插件声明了一个文件页（`openWithOnly`，因此只出现在「打开方式」中，不会成为默认查看器）。对文件选择
「打开方式」→「Hex Editor」即可编辑。远程文件与本地文件的操作方式相同。

## 环境要求

manifest 要求 Winc `>=0.4.0`（插件协议 48：画布 `edit`、`winc/readFile` 的 `range` 与 `tab`、
`winc/writeFile` 的 `edits`、`appearance`）。

插件以原生程序 `.winc-bin/winc-hexeditor`（Windows 上为 `.winc-bin/winc-hexeditor.exe`）的形式
在插件目录中运行。自行构建时执行 `cargo build --release`，再从 cargo 的 target 目录将
`winc-hexeditor` 复制到 `.winc-bin`。插件不附带字体：优先使用 Winc `appearance.font.family` 指定的
字体，找不到时回退到平台系统等宽字体。

## 使用方法

- **焦点。** 仅在画布获得键盘焦点后才会显示光标线与单字节光标高亮。Winc 在首次按下时授予焦点，
  并通过 `winc/focused` 通知插件；点击一次即可开始输入。正在编辑的字节会在十六进制栏与 ASCII 栏
  同时高亮，且仅在正在编辑的那一栏加下划线。
- **移动。** 点击十六进制或 ASCII 栏的任意位置，或使用方向键、Page Up、Page Down、Home 与 End。
  在十六进制栏中，左右键在字节的高、低半字节之间移动。按住 Shift 可扩展选区。
- **编辑。** 在十六进制栏输入十六进制数字（每个字节两位），在 ASCII 栏输入可打印字符。Backspace
  与 Delete 清除半字节或字节；编辑均为就地覆写，不会插入或删除字节。撤销与重做最多保留 256 KiB
  改动或 1024 个批次。
- **剪贴板。** 复制、剪切、粘贴与全选使用 Winc 的编辑命令。复制时，十六进制栏输出十六进制文本；
  ASCII 栏且所选字节全部可打印时输出纯文本。粘贴在十六进制栏接受成对的十六进制字节，在 ASCII 栏
  接受纯文本。
- **保存。** 通过 Winc 常规的保存流程完成。插件将改动合成为单次按范围写入的 `winc/writeFile`
  补丁；改动过多、无法放进一次请求时，改为按 512 KiB 分块流式写入整个文件。即使没有改动，也会发送
  空补丁以完成保存流程。若文件在打开期间被磁盘上的其它程序修改，Winc 会拒绝写入；插件随后丢弃过期
  改动、重新读取文件长度并提示用户。

## 权限

- `file`（`scope: all`）：文件页需要打开磁盘与远程主机上任意位置的二进制文件，并在整个会话中按块
  读取。「用户用本编辑器打开任意文件」无法用更窄的范围表达，这正是「打开方式」中按文件选择本页的
  意义所在。写入仅限保存流程：`winc/writeFile` 只接受正在进行中的 `winc/save` 所提供的
  `saveToken`，且文件自打开后在磁盘上发生变化时 Winc 会拒绝写入。

## 已知限制

- 只能就地覆写字节，不能插入、删除字节或改变文件大小。
- 按范围补丁的请求体上限约为 1 MiB，整文件流式写入保持在 Winc 的 16 MiB 内联文件限制内。超出该
  能力的改动会被拒绝，不会只写入一部分。
- 单次粘贴上限为 256 KiB；单次复制上限为 256 KiB（随帧回复内联返回时上限为 32 KiB）。
- 仅缓存可见区块（64 KiB × 64 块）；超大文件在滚动过程中按块读取。
- 字体度量来自 Winc 报告的字体；若找不到可用字体，则使用平台系统等宽字体回退，字符间距可能与
  编辑器略有差异。

## 目录结构

- `plugin.json` — manifest：文件页、权限与各平台程序路径。
- `src/main.rs` — 入口与语言表。
- `src/model.rs` — 文档模型：改动、半字节光标与选区、批量撤销与重做、块缓存、粘贴解析与保存区间合并。
- `src/font.rs` — 将 `appearance.font.family` 解析为字体文件路径或系统字体目录中的 family 名称，
  找不到时回退到 Menlo、Consolas 或 DejaVu Sans Mono。
- `src/render.rs` — RGBA 帧绘制：偏移、十六进制与 ASCII 栏、选区、光标与主题颜色，按编辑器的字号、
  行高与配色排版。
- `src/protocol.rs` — Winc 会话：页面生命周期、`winc/canvasFrame` 事件（按键、编辑、指针、滚轮）、
  剪贴板、带版本探测的 `winc/readFile` 范围读取，以及 `winc/save` → `winc/writeFile` 保存流程。
- `locales/` — 英文与简体中文的用户可见文案。
