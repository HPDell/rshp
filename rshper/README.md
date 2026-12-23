# rshper

`rshper` 是使用 `rshp` 和 GPUI Kit 开发的桌面矢量数据查看器。

## 界面主题

界面使用 GPUI Kit 的语义主题色和组件，地图背景随当前主题变化。顶部工具栏提供打开文件、追加图层、面板切换及地图缩放操作，底部状态栏显示当前文件、要素数和 CRS。下方截图为旧版布局，操作入口以本文说明为准。

## 功能

- 通过系统文件选择器或命令行打开 Shapefile、GeoJSON、GeoPackage 等文件；`Open` 会清除原有数据，只显示新文件。
- 标题栏左侧提供 `File`、`View`、`Help` 菜单，中央显示选中图层的名称。
- `File > Open Recent` 和 `File > Add Recent` 共用最近成功打开的 8 个文件，分别用于替换当前数据和追加图层；记录保存在 `$XDG_CONFIG_HOME/rshper/recent-files`，未设置该变量时保存在 `~/.config/rshper/recent-files`。
- `File > Add` 和 `File > Add Recent` 将新数据追加到当前图层树，保留已有图层；多图层数据全部追加并只显示其中第一个图层，新数据自动使用当前地图 CRS。当前为无地理基准的工程 CRS 时，保留新数据的原始笛卡尔坐标。
- 使用 GPUI Kit 的自绘标题栏和平台窗口控制，支持最小化、最大化、关闭、拖动和调整窗口大小。Linux 上由窗口管理器决定能否使用客户端装饰。
- GeoPackage 多图层全部加载，默认只显示第一个图层，不创建业务图层组。
- 图层树显示图层组层级，复选框指示实际可见状态，图层组支持展开和折叠。
- `View > Layers` 或面板上的 `Hide` 可隐藏整个图层树，需要时可再次展开；无文件或单图层时默认隐藏，多图层文件自动展开。
- 属性表默认折叠。
- 属性表显示 FID 和全部字段，点击图层名称打开，支持空值、数字、列表字段、双向滚动和分页。
- 属性表可通过 `View > Attributes` 展开或隐藏，也可使用面板上的 `Hide` 收起。底部使用 GPUI Kit 分页器，右侧可选择每页 10、20、50 或 100 个要素。表格只为显示到的单元格生成文本。
- 地图支持拖动平移和滚轮缩放，也可通过工具栏右侧的缩小、放大和适配可见图层按钮控制视图。
- `Symbology`：地图右侧紧凑符号面板，按要素勾选并折叠参数分区。
- 首次打开文件时采用第一个图层的 CRS，后续文件沿用当前显示 CRS。
- 底部状态栏右侧显示当前 CRS（如 `EPSG:4326`，未设置时为 `None`），点击可打开 CRS 选择器。
- 读取 PROJ 数据库，支持按编码、名称、地区和投影方法搜索全部 CRS，并通过键盘或鼠标选择后重投影。

## 符号编辑

点击 `View > Symbology` 打开地图右侧的紧凑符号面板：

- 顶部复选框选择要显示的可视化要素。
- 参数按 `Fill`、`Color`、`Size`、`Shape/Lty`、`Alpha`、`Pattern` 顺序排列，每组可独立展开或折叠。
- 每个分区独立保存映射方式、属性字段和符号参数，不同可视化要素互不影响。
- `Constant` 固定值直接编辑符号参数，不显示属性选择。
- `Continuous` 连续映射仅列出数值字段，提供默认线性的可拖动曲线；点击曲线可添加控制点。
- `Classified` 分级映射仅列出数值字段，显示真实属性直方图，可调整分级数量并编辑各区间端点。
- `Discrete` 单一映射仅列出整数和文本字段，逐类别设置符号值。
- `Shape/Lty` 只提供固定值和单一映射；其他要素支持四种方式。
- `Fill`、`Color` 和 `Pattern` 的连续与分级映射提供可编辑色带。

- `Fill`、`Color`：常量调色板或属性颜色映射。
- `Size`：按当前图层的几何类型显示点大小、线宽或面边界宽度。固定值支持输入正数或用加减按钮调整，单位为像素，也可切换到连续、分级和离散映射。
- `Shape/Lty`：点形状、图片图标、线型、面图案、linejoin 和 lineend。
- `Alpha`：填充与边界透明度。
- `Pattern`：面图案颜色、大小和密度。

映射属性通过 GPUI Kit 下拉框选择。图片图标通过 `Image...` 文件选择器加载。每次修改映射、曲线、区间、类别值或色带后，地图都会清理对应简化与网格缓存并重新绘制。

![rshper 符号编辑器](docs/images/symbology.png)

## 运行截图

### 主界面

打开 GeoJSON 后的图层列表、地图和菜单栏：

![rshper 主界面](docs/images/main-window.png)

### 属性表

属性表支持动态字段列、空值、列表字段、双向滚动和分页：

![rshper 属性表](docs/images/attribute-table.png)

## 运行

从 Workspace 根目录运行。`build.rs` 会从 `CONDA_PREFIX` 或 `gdal-config --prefix` 自动检测原生库目录；未使用 Conda 时，请先安装 README 中列出的系统开发库。

```bash
cargo run -p rshper
cargo run -p rshper -- rshp/examples/data/demo.geojson
```

`File` 菜单将 `Open`、`Open Recent` 放在第一组，将 `Add`、`Add Recent` 放在第二组。前一组替换当前数据，后一组追加图层；`File > Quit` 退出应用。`View` 菜单控制图层树、属性表和符号面板，并打开 CRS 选择器。`Help > About` 显示版本、技术栈和仓库地址，About 弹窗可按 `Esc` 关闭。

点击 `View > CRS` 或底部状态栏右侧的 CRS 标签，打开居中浮动的命令面板式坐标系选择器。输入编码、名称、地区或投影方法进行搜索，使用方向键和回车或鼠标选择结果，按 `Esc` 关闭。

![rshper CRS 命令面板](docs/images/crs-palette.png)

## 测试

```bash
cargo test -p rshper
cargo clippy -p rshper --all-targets -- -D warnings
```

测试包括真实矢量数据读取、默认 CRS、首图层显隐、PROJ 数据库搜索、CRS 搜索与选择、独立映射字段、连续曲线、分级区间、离散类别值和色带，以及地图交互。涉及 GPUI 或原生库升级时，还需在 Linux 图形环境中启动应用并进行端到端验证。

## 发布

`rshper` 独立维护版本，标签使用 `rshper-v<version>`，例如 `rshper-v0.2.0`。

发布前必须确认 `rshper/Cargo.toml` 中声明的 `rshp` 版本已经发布到 crates.io，然后执行：

```bash
cargo test -p rshper
cargo publish -p rshper
git tag rshper-v0.2.0
```
