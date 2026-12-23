# pptx-squash

一个用 Rust 编写的 PowerPoint 瘦身工具。它从 `.pptx` 移除内嵌音视频及相关播放设置，保留已有的封面图、版面和普通动画。生成的文件无法恢复已移除的媒体，请保留原稿。

## 构建和使用

使用 Rust 1.89 或更新版本构建。运行时不需要 PowerPoint。macOS 使用系统 AVFoundation 提取首帧，编译时需要 Xcode 命令行工具。其他平台或系统解码失败时，提取首帧需要 PATH 中的 ffmpeg。发布包不包含 FFmpeg，已有封面时不会调用它。

```sh
cargo build --release --locked
./target/release/pptx-squash input.pptx
./target/release/pptx-squash input.pptx output.pptx
```

省略输出路径会生成 `input.squashed.pptx`。程序会报告删除的媒体文件数和处理前后的字节数，并且不会覆盖任何已有文件。

Rust 库也提供 `pptx_squash::squash(input, output)`，返回同样的统计数据。

## 处理范围

- 识别 Open XML 中的内嵌音视频关系，清理受影响的媒体关系、播放动作和媒体播放时间节点。
- 保留现有封面图和外部媒体链接。内嵌视频没有封面图或图片引用丢失时，自动提取首帧并以 JPEG 图片放回原位，沿用原有位置和尺寸。同一视频只取帧一次。取帧失败时停止处理，不写入输出文件。仍被其他关系引用的共享媒体文件会保留。
- 未修改的 ZIP 条目直接复制压缩数据。没有可移除内容时，输出是原文件的逐字节副本。
- 支持标准 `.pptx`。遇到需要修改的数字签名文稿、加密文件或无法安全清理的媒体标记，会报错并保留原稿。

## 体积与验证

发布构建启用了体积优化、链接时优化、单代码生成单元和符号剥离。ZIP 库仅启用所需的 Deflate 支持。

| 构建配置 | macOS Apple Silicon，Rust 1.100.1 |
| --- | ---: |
| 同源码，Cargo 默认发布配置 | 1,209,208 字节 |
| 项目发布配置 | 605,824 字节（约 592 KiB） |

同机对比缩小约 49.9%。无封面的 MP4 样例由 296,842 字节降到 121,559 字节。重新读取后，首帧图片与原视频形状的位置和尺寸一致。另用首帧红色、第二帧蓝色的自制短片验证了输出画面为红色。

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

## 许可证

项目使用 [MIT](LICENSE)。[PPt Squash](https://github.com/leeds-beckett-digital-learning/pptsquash) 使用 Apache-2.0，本项目仅参考其公开 README 中的功能描述和许可证信息，代码与测试独立编写，未复制其代码或素材。

分发桌面版二进制时，请随附 [LICENSE](LICENSE)、[THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt) 和对应构建工具链的 Rust 运行库许可文件。`licenses/rust/` 存放本次构建使用的 Rust 1.100.1 运行库许可和声明。
