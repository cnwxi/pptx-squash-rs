# pptx-squash

一个用 Rust 编写的 PowerPoint 瘦身工具。它从 `.pptx` 移除内嵌音视频及相关播放设置，默认同时压缩图片、移除内嵌字体。生成的文件无法恢复已移除的媒体，请保留原稿。

## 图形界面

![PPTX Squash 界面](docs/gui.png)

从 [最新正式版](https://github.com/cnwxi/pptx-squash-rs/releases/latest) 下载对应平台的包并完整解压。每个包都包含图形界面、命令行工具和独立的 FFmpeg 程序。无需安装 PowerPoint 或另行安装 FFmpeg。

| 平台 | 包名后缀 | 启动方式 |
| --- | --- | --- |
| Windows x64 | windows-x64 | 打开 `pptx-squash-gui.exe` |
| macOS Apple Silicon | macos-arm64 | 打开 `PPTX Squash.app` |
| macOS Intel | macos-x64 | 打开 `PPTX Squash.app` |
| Linux x64 | linux-x64 | 解开 tar.gz 后运行 `./pptx-squash-gui` |

将文件拖到窗口或点击选择，按需更改保存位置，然后点击「开始瘦身」。若要保留原图或字体，请取消勾选相应选项。处理在后台进行。请勿单独移动可执行文件。Windows 版使用 CPU 绘制界面，通过系统 GDI 显示，支持没有 GPU 或现代 OpenGL 驱动的交互式云桌面和远程桌面。macOS 应用使用本地签名，未经过 Apple 公证。Linux 需要图形桌面和 OpenGL。文件选择器使用 XDG Desktop Portal。

GUI 内置 Noto Sans CJK SC Regular 2.004 的精简版，约 1.5 MiB，包含界面文字和 GB 2312 常用汉字，无需安装中文字体。遇到子集之外的文件名字符时，会尝试使用系统字体补充。命令行程序不包含字体。

## 从源码运行

使用 Rust 1.92 或更新的稳定版。macOS 编译还需要 Xcode 命令行工具。以下命令分别启动图形界面和命令行工具。

```sh
cargo run --locked --release --features gui --bin pptx-squash-gui
cargo build --locked --release
./target/release/pptx-squash input.pptx
./target/release/pptx-squash input.pptx output.pptx
./target/release/pptx-squash --keep-images --keep-fonts input.pptx
```

程序优先调用同目录下的 `ffmpeg` 或 `ffmpeg.exe`。从源码运行且没有随附 FFmpeg 时，macOS 尝试使用 AVFoundation，其他平台或系统解码失败时从 PATH 查找 FFmpeg。

省略输出路径会生成 `input.squashed.pptx`。程序会报告移除的音视频和字体文件数、压缩的图片数以及处理前后的字节数，并且不会覆盖任何已有文件。

Rust 库提供 `pptx_squash::squash(input, output)` 和 `squash_with_options(input, output, options)`，返回同样的统计数据。

## 处理范围

- **压缩图片**。处理 `ppt/media/` 里由图片关系引用的 JPEG、PNG 和 BMP。最长边限制为 1600 像素，不放大小图。JPEG 质量为 70，不透明 PNG 和 BMP 比较 JPEG 与 PNG 的大小，透明图保留透明度。仅当新数据比原 ZIP 条目更小时才替换。跳过动画、矢量图、极小图片、超限图片和解码失败的图片。图片压缩有损，精细图表或打印稿建议使用 `--keep-images`。
- **删除内嵌字体**。移除文稿的嵌入字体列表、嵌入设置和字体关系，删除没有其他关系引用的字体文件。保留文字及字体名称。其他设备缺少原字体时可能发生替换、换行或版面变化。使用 `--keep-fonts` 可保留原字体。
- 识别 Open XML 中的内嵌音视频关系，清理受影响的媒体关系、播放动作和媒体播放时间节点。
- 保留现有封面图和外部媒体链接。内嵌视频没有封面图或图片引用丢失时，自动提取首帧并以 JPEG 图片放回原位，沿用原有位置和尺寸。同一视频只取帧一次。取帧失败时停止处理，不写入输出文件。仍被其他关系引用的共享媒体文件会保留。
- 未修改的 ZIP 条目直接复制压缩数据。没有可移除内容时，输出是原文件的逐字节副本。
- 支持标准 `.pptx`。遇到需要修改的数字签名文稿、加密文件或无法安全清理的媒体标记，会报错并保留原稿。

## 云端构建和验证

- [应用工作流](.github/workflows/build.yml) 在推送 main、提交拉取请求或手动运行时构建四个版本。CI 从 `Cargo.toml` 的 `package.version` 读取版本号。main 分支的四个包全部通过测试后，自动创建 `v<版本号>` 正式 Release，附带 SHA256SUMS。已有同名 Release 时保留原文件，其他构建结果可在 Actions 的 Artifacts 下载。发布新版只需修改 Cargo.toml 版本并同步 Cargo.lock。它只下载 [ffmpeg-8.1.4-r1](https://github.com/cnwxi/pptx-squash-rs/releases/tag/ffmpeg-8.1.4-r1) 的对应文件，并按仓库内的 [SHA-256 清单](scripts/ffmpeg.sha256) 校验。打包测试清空 PATH，使用双帧视频验证首帧 JPEG 写入和原视频移除。
- [FFmpeg 工作流](.github/workflows/ffmpeg.yml) 仅手动触发。它校验上游源码，再用 [构建脚本](scripts/build-ffmpeg.sh) 编译独立的 LGPL 程序。升级时先使用新预发布标签构建，核对资产并更新应用工作流和哈希清单。不要覆盖已有版本。
- Rust 发布配置使用体积优化、LTO、单代码生成单元和符号剥离。GUI 为可选功能，单独编译 CLI 时不引入 egui。FFmpeg 关闭网络、音频解码和无关编码器，仅保留常见视频格式及 JPEG 输出。精简版未覆盖所有编码格式，例如 AV1。

```sh
cargo test --locked --features gui
cargo clippy --locked --all-targets --features gui -- -D warnings
```

## 许可证

项目使用 [MIT](LICENSE)。[PPt Squash](https://github.com/leeds-beckett-digital-learning/pptsquash) 使用 Apache-2.0，本项目仅参考其公开 README 中的功能描述和许可证信息，代码与测试独立编写，未复制其代码或素材。

字体子集 Squash Sans SC 使用 [SIL OFL 1.1](licenses/font/OFL.txt)，[版权和修改说明](licenses/font/NOTICE.txt) 随包分发。若需重新生成，可下载 [Noto Sans CJK SC 原字体](https://github.com/notofonts/noto-cjk/raw/Sans2.004/Sans/OTF/SimplifiedChinese/NotoSansCJKsc-Regular.otf)，使用 `uv run --with fonttools==4.65.0 python scripts/subset-font.py NotoSansCJKsc-Regular.otf`。常规编译直接使用仓库中的字体子集。

发布包中的 FFmpeg 是独立进程，按 LGPL 2.1 或更新版本分发。可从[固定预发布页](https://github.com/cnwxi/pptx-squash-rs/releases/tag/ffmpeg-8.1.4-r1)取得对应源码、构建脚本和校验值。可使用同名兼容程序替换。FFmpeg 版权归 FFmpeg 开发者所有，详见 [FFmpeg 许可声明](licenses/ffmpeg/LICENSE.md)。

分发时请保留 LICENSE、THIRD_PARTY_NOTICES.txt、打包时生成的 DEPENDENCIES.txt 和 licenses 目录。第三方依赖分别遵循自身许可证。
