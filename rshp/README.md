# rshp

`rshp` 是基于 GPUI、GDAL、GEOS 和 PROJ 的矢量地图组件库。

## 公共 API

- `VectorDataset`：读取 Shapefile、GeoJSON、GeoPackage 等矢量数据并保留源 CRS。
- `Feature`、`Attribute`、`AttributeValue`：按字段顺序保存要素属性，支持空值、整数、浮点数和文本。
- `LayerTree`：管理图层组、矢量图层、父子关系和显隐状态。
- `MapView`：绘制可见图层，提供平移、缩放、右下角浮动缩放按钮、Fit 和 CRS 重投影。
- `Viewport`：处理地图坐标与屏幕坐标转换。
- `CrsInfo`：保存 CRS 定义和显示名称。

应用不得通过该包实现文件选择器或具体 CRS 选择界面；这些逻辑属于 `rshper`。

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
