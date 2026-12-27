# 一个插件的每个参数，AE 和 BAE 逐张比（macOS）

```sh
python3 tools/aex-sweep/sweep.py --list                      # 装了哪些第三方效果
python3 tools/aex-sweep/sweep.py --effect "VIDEOCOPILOT LightSaber" --bae <bae> --out /private/tmp/bae-sweep/saber
```

它给每个菜单的每一项、每个开关的两种状态、每个滑块的两三个值各建一个合成，别的参数都不动。真 AE 画一帧，存下工程；BAE 打开这个工程画同一帧。最后按差别从大到小列表，全部在 `table.txt`，图在 `ae/` 和 `bae/`。Saber 有 195 种取值，一分钟左右。同时只开一个 AE、两个 BAE。

- AE 不开窗口（`tools/ae/ae_script`），不碰用户的 AE、设置和插件文件夹。插件没有装进系统时，`--plug-ins <文件夹>` 让 AE 和 BAE 都从那里读，不用管理员密码。
- AE 的图只画一次：同一个 `--out` 再跑，只重画 BAE 的。换了插件版本才加 `--again`。
- 要 `numpy` 和 `Pillow`。BAE 要用自己的设置和缓存时加 `--home <文件夹>`。
- 效果要别的东西才有画面时，用 `--setup` 给一段脚本：`function setup(comp, layer, effect) {}`。`camera()`、`light()`、`words()`、`outline()` 已经有了，`setups/` 里有现成的：摄像机、摄像机加灯光、文字加蒙版、三维图层、声音（先跑 `setups/sound.py`）。
- `--start '{"Core Type": 3}'` 让每个合成都先设好这些参数，`--only` 只试名字里有这几个字的参数。
- 只比 8 位和 16 位。AE 26.2.1 在 32 位工程里用 `saveFrameToPng` 存出来的图只有十分之一亮（`sampleImage` 读到的数是对的），32 位要用 `sampleImage` 逐点比。

不会动的：带授权的插件没有登录时照样画出水印或者停下，工具不处理；蓝宝石在没有窗口的 AE 里会自己退出，要用 `aerender`。

## Trapcode

```sh
tools/aex-sweep/trapcode.sh <bae> <python> [名字的一部分]
```

装好、登录以后跑这一条：12 个效果，每个配上它要的场景，把所有参数比一遍，结果在 `/private/tmp/bae-sweep/<名字>-<场景>/`。

| 效果 | 场景 | 还要在窗口里走的 |
| --- | --- | --- |
| Particular | 普通、移动的摄像机、灯光发射、文字和蒙版发射、图层发射 | Designer 窗口、曲线控件、播放的帧数 |
| Form | 普通、摄像机、图层贴图、声音 | Designer 窗口、播放的帧数 |
| Mir | 摄像机、灯光阴影 | |
| Tao | 摄像机、蒙版路径 | |
| 3D Stroke | 曲线蒙版、自带摄像机 | |
| Shine | 文字、调整图层 | 预设 |
| Starglow | 调整图层、文字 | 预设 |
| Lux | 聚光灯、点光、环境光 | |
| Horizon | 摄像机 | |
| Echospace | 三维图层 | “设置”按钮会新建图层和表达式 |
| Sound Keys | 带节拍的声音 | 在频谱上画框，“应用”写出关键帧 |
| Geo | 三维图层、文字 | 选文件 |
