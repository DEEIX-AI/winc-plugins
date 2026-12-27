# Markdown 列表配色

在 Winc 自带的 Markdown 源码视图中，分别设置无序列表符号和有序列表编号的颜色。插件保留文件关联、原生预览和其他语法高亮。

## 安装与设置

需要 Winc 0.4.0 或更高版本。请先在 Winc 中打开 Markdown 文件所在的文件夹。插件只对当前工作区内的文件和未命名文档生效。

1. 在「设置 → 插件」中安装并启用「Markdown 列表配色」。
2. 查看权限。Winc 需要工作区文件权限来发送 Markdown 文档内容，需要进程权限来运行插件。插件只在内存里处理打开的文档，返回着色范围，关闭文档后释放相应内容。它不会写入文件或访问网络。
3. 打开 Markdown 文件，切到源码或分栏模式。在插件设置中分别选择「无序列表符号」和「有序列表编号」的颜色。默认使用「关键字」和「数字」。任一项都可以选「关闭」，恢复原有配色。

每项可选当前主题的八种语法颜色。部分主题会为多个选项使用同一颜色。Winc 的 `winc/setColors` 只接收语法类别，暂不支持单独填写十六进制色值或改变原生预览配色。

## 示例

````markdown
- 草稿
  + [ ] 校对
  * 发布

1. 构建
2. 测试

12) 归档

---

```text
- 代码块中保持原样
1. 这里也不着色
```
````

插件只为列表标记着色，包括 `12)` 中的右括号。它通过 CommonMark 解析识别嵌套和引用中的列表，跳过开头的 YAML 元数据、代码块、分隔线和普通文本。

## 从源码构建

在 macOS、Linux 或 Windows 上用稳定版 Rust 和 Cargo，在仓库根目录执行以下命令。

```sh
cargo test --locked -p winc-markdown-list-colors
cargo run --locked --release -p winc-markdown-list-colors -- --selftest
winc plugin check plugins/markdown-list-colors
```

开发时，把 `target/release/` 中的插件程序复制到 `plugins/markdown-list-colors/.winc-bin/`，Windows 下保留 `.exe` 后缀。将该插件目录作为开发插件加载。官方插件目录所需的程序由仓库的原生插件发布流程生成。
