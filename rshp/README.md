# rshp

`rshp` 是基于 GPUI、GDAL、GEOS 和 PROJ 的矢量地图组件库。

## 公共 API

- `VectorDataset`：读取 Shapefile、GeoJSON、GeoPackage 等矢量数据并保留源 CRS。
- `Feature`、`Attribute`、`AttributeValue`：按字段顺序保存要素属性，支持空值、整数、浮点数和文本。
- `LayerTree`：管理图层组、矢量图层、父子关系和显隐状态。
- `MapView`：绘制可见图层，提供平移、缩放、右下角浮动缩放按钮、Fit 和 CRS 重投影；背景与按钮颜色可通过 `MapStyle` 配置。绘制时按不超过 1 像素对应的地图距离使用 GDAL 保持拓扑简化，并按比例尺缓存结果；点要素跳过无效简化，静态圆点通过圆角 Quad 和 GPUI 绘制层合批，避免逐帧路径细分和逐点空间索引插入；面要素按简化档位缓存填充与描边三角网格，每帧仅变换网格坐标。
- `symbology`：tmap 风格符号模型，支持点/线/面参数、图片符号、线型、面图案和透明度。
- `Scale`、`SymbolValue`：支持常量、连续、分级和离散属性映射。
- `Viewport`：处理地图坐标与屏幕坐标转换。
- `CrsInfo`：保存 CRS 定义和显示名称。

应用不得通过该包实现文件选择器或具体 CRS 选择界面；这些逻辑属于 `rshper`。

## 符号系统

符号参数参照 [tmap](https://r-tmap.github.io/tmap/)：

- 点：`size`、`fill`、`col`、`shape`、`lwd`、`lty`、`fill_alpha`、`col_alpha`。
- 线：`col`、`lwd`、`lty`、`col_alpha`、`linejoin`、`lineend`。
- 面：上述边界参数，以及 `fill`、`fill_alpha`、`pattern`、`pattern_col`、`pattern_size`、`pattern_density`。

`Scale::continuous` 用于线性连续插值，`Scale::continuous_with_curve` 用于分段线性曲线映射，`Scale::classified` 用于断点分级，`Scale::discrete` 用于类别值映射。`PointShape::Image` 可加载 PNG、JPEG、GIF、WebP、BMP 或 TIFF 图片作为点符号。面图案支持 hatch、crosshatch 和 dots。

```rust
use rshp::symbology::{LayerSymbology, Scale, SymbolValue};

let mut symbols = LayerSymbology::new(color);
symbols.points.size = SymbolValue::Mapped(Scale::continuous(
    "population",
    [0.0, 1_000_000.0],
    [4.0, 24.0],
));
map_view.set_layer_symbology(layer_id, symbols, cx);
```

不包含 tmap 的 legend、compass、scalebar、layout 和 style 设置。

## 示例

从 Workspace 根目录运行：

```bash
cargo run -p rshp --example viewer
cargo run -p rshp --example viewer -- rshp/examples/data/demo.geojson
```

基本用法：

```rust
use rshp::{MapView, VectorDataset};

let dataset = VectorDataset::open("data.gpkg")?;
let map = MapView::new(dataset);
```

## 测试

```bash
cargo test -p rshp
cargo clippy -p rshp --all-targets -- -D warnings
```

修改本包后，还需运行 `rshper` 做真实文件打开和交互验证。

## 发布

`rshp` 独立维护版本，标签使用 `rshp-v<version>`，例如 `rshp-v0.2.0`。

```bash
cargo test -p rshp
cargo publish -p rshp
git tag rshp-v0.2.0
```

发布完成后才能发布依赖该版本的 `rshper`。
