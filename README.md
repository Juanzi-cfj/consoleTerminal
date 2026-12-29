# Serial Console

高性能、低内存的跨平台多串口分屏终端，基于 **Rust + egui (`eframe`) + `serialport` + `vt100`** 构建，产出单文件原生可执行程序，支持 **macOS / Windows / Linux**。

## 核心特性

- **多串口与自由分屏**：类似 tmux / iTerm2 的递归分屏树（水平/垂直无限拆分、拖拽调整比例、焦点快捷键切换），每个窗格独立管理一个串口会话，并自动防重打开同一串口。
- **完整 VT100 / ANSI 终端仿真**：支持 ANSI 16/256/真彩色、光标定位、备用屏幕（`vim`、`top` 等全屏 TUI）、方向键、Tab 补全、`Ctrl+C`/`Ctrl+D` 等控制序列。
- **实时输入与回显**：聚焦即按键直发串口（独立写通道低延迟），默认依赖远端回显，折叠设置支持一键切换 **本地回显 (Local Echo)** 与回车换行（`CR` / `LF` / `CRLF`）。
- **串口参数与断线自动重连**：窗格顶栏展示串口下拉（自动热插拔刷新）与波特率（常见预设 + 自定义输入），`8N1`/校验/停止位/流控收进折叠弹窗；USB 拔插掉线后自动重连。
- **高性能低内存**：GPU 加速批次渲染，每窗格固定 5000 行环形滚动缓冲，支持鼠标划选/双击选词、复制粘贴与一键清屏。

## 本地构建

```bash
# 运行单元测试
cargo test

# 编译 Release 可执行文件
cargo build --release
# macOS / Linux 产物: target/release/serial-console
# Windows 产物:       target/release/serial-console.exe
```

## 跨平台自动构建

推送至 GitHub 后，[.github/workflows/build.yml](.github/workflows/build.yml) 会自动编译并上传以下平台的原生二进制产物：
- `serial-console-macos-arm64`
- `serial-console-macos-x86_64`
- `serial-console-windows-x86_64.exe`
- `serial-console-linux-x86_64`

## 常用快捷键

| 操作 | macOS | Windows / Linux |
| --- | --- | --- |
| 向右分屏 | `Cmd + D` | `Ctrl + Shift + D` |
| 向下分屏 | `Cmd + Shift + D` | `Ctrl + Shift + E` |
| 关闭当前分屏 | `Cmd + W` | `Ctrl + Shift + W` |
| 清屏 | `Cmd + K` | `Ctrl + Shift + K` |
| 切换分屏焦点 | `Cmd + Option + 方向键` | `Ctrl + Alt + 方向键` |
| 复制 / 粘贴 | `Cmd + C` / `Cmd + V` | `Ctrl + Shift + C` / `Ctrl + Shift + V` |
| 缩放字号 | `Cmd + =` / `-` / `0` | `Ctrl + =` / `-` / `0` |
| 滚动历史 | 鼠标滚轮 / `Shift + PgUp/PgDn` | 鼠标滚轮 / `Shift + PgUp/PgDn` |
