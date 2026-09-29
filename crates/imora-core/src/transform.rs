//! gallery's `utils/transform.ts`: points of the original photo moved through its edits, for face and
//! text boxes shown on the edited photo, and back again for faces tagged on it. the arithmetic follows
//! the `transformation-matrix` package step for step so the results round the same way.

use serde_json::Value;

#[derive(Clone, Copy, Debug)]
struct Matrix {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

const IDENTITY: Matrix = Matrix { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };

fn multiply(m1: Matrix, m2: Matrix) -> Matrix {
    Matrix {
        a: m1.a * m2.a + m1.c * m2.b,
        c: m1.a * m2.c + m1.c * m2.d,
        e: m1.a * m2.e + m1.c * m2.f + m1.e,
        b: m1.b * m2.a + m1.d * m2.b,
        d: m1.b * m2.c + m1.d * m2.d,
        f: m1.b * m2.e + m1.d * m2.f + m1.f,
    }
}

/// `compose`, which multiplies from the left.
fn compose(matrices: &[Matrix]) -> Matrix {
    matrices.iter().skip(1).fold(matrices[0], |m, next| multiply(m, *next))
}

fn translate(x: f64, y: f64) -> Matrix {
    Matrix { e: x, f: y, ..IDENTITY }
}

fn rotate(angle: f64) -> Matrix {
    let (cos, sin) = (angle.cos(), angle.sin());
    Matrix { a: cos, c: -sin, e: 0.0, b: sin, d: cos, f: 0.0 }
}

/// `flipY` for a horizontal mirror, `flipX` for a vertical one.
fn flip(horizontal: bool) -> Matrix {
    if horizontal { Matrix { a: -1.0, ..IDENTITY } } else { Matrix { d: -1.0, ..IDENTITY } }
}

fn apply(m: Matrix, (x, y): (f64, f64)) -> (f64, f64) {
    (m.a * x + m.c * y + m.e, m.b * x + m.d * y + m.f)
}

/// a javascript number in json, whole values without a fraction and `-0` as `0`.
fn number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() < 9e15 { Value::from(value as i64) } else { serde_json::json!(value) }
}

/// the edits as gallery stores them, `{ action, parameters }` in sequence order.
pub struct Edits<'a>(pub &'a [Value]);

impl Edits<'_> {
    fn crop(&self) -> Option<(f64, f64, f64, f64)> {
        let crop = self.0.iter().find(|e| e["action"] == "crop")?;
        let p = &crop["parameters"];
        let n = |k: &str| p[k].as_f64().unwrap_or(0.0);
        Some((n("x"), n("y"), n("width"), n("height")))
    }
}

/// `transformPoints`: the points, then the size of the picture they end up on.
pub fn transform_points(
    points: &[(f64, f64)],
    edits: &Edits,
    start: (f64, f64),
    inverse: bool,
) -> (Vec<(f64, f64)>, f64, f64) {
    let (mut width, mut height) = start;
    let mut points = points.to_vec();
    if !inverse && let Some((x, y, w, h)) = edits.crop() {
        points = points.iter().map(|(px, py)| (px - x, py - y)).collect();
        (width, height) = (w, h);
    }
    let sequence: Vec<&Value> = if inverse { edits.0.iter().rev().collect() } else { edits.0.iter().collect() };
    for edit in sequence {
        let matrix = match edit["action"].as_str() {
            Some("rotate") => {
                let degrees = edit["parameters"]["angle"].as_f64().unwrap_or(0.0);
                let radians = (degrees * std::f64::consts::PI) / 180.0;
                let sideways = degrees == 90.0 || degrees == 270.0;
                let (new_width, new_height) = if sideways { (height, width) } else { (width, height) };
                let m = compose(&[
                    translate(new_width / 2.0, new_height / 2.0),
                    rotate(if inverse { -radians } else { radians }),
                    translate(-width / 2.0, -height / 2.0),
                ]);
                (width, height) = (new_width, new_height);
                m
            }
            Some("mirror") => compose(&[
                translate(width / 2.0, height / 2.0),
                flip(edit["parameters"]["axis"] == "horizontal"),
                translate(-width / 2.0, -height / 2.0),
            ]),
            _ => continue,
        };
        points = points.iter().map(|p| apply(matrix, *p)).collect();
    }
    if inverse && let Some((x, y, _, _)) = edits.crop() {
        points = points.iter().map(|(px, py)| (px + x, py + y)).collect();
    }
    (points, width, height)
}

/// `getDimensions`: the exif size, sideways orientations swapped, zero when unknown.
pub fn dimensions(width: Option<f64>, height: Option<f64>, orientation: Option<&str>) -> (f64, f64) {
    let (Some(width), Some(height)) = (width.filter(|w| *w != 0.0), height.filter(|h| *h != 0.0)) else {
        return (0.0, 0.0);
    };
    let flipped = orientation
        .and_then(|o| o.trim().parse::<f64>().ok())
        .is_some_and(|o| [5.0, 6.0, 7.0, 8.0, -90.0, 90.0].contains(&o));
    if flipped { (height, width) } else { (width, height) }
}

/// `transformFaceBoundingBox`: a face box on the edited photo, whole pixels.
pub fn face_box(face: &mut serde_json::Map<String, Value>, edits: &Edits, image: (f64, f64)) {
    if edits.0.is_empty() {
        return;
    }
    let n = |k: &str| face.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    let (sx, sy) = (image.0 / n("imageWidth"), image.1 / n("imageHeight"));
    let points =
        [(n("boundingBoxX1") * sx, n("boundingBoxY1") * sy), (n("boundingBoxX2") * sx, n("boundingBoxY2") * sy)];
    let (moved, width, height) = transform_points(&points, edits, image, false);
    let (p1, p2) = (moved[0], moved[1]);
    let set = |face: &mut serde_json::Map<String, Value>, key: &str, value: f64| {
        face.insert(key.into(), number(value));
    };
    set(face, "boundingBoxX1", p1.0.min(p2.0).trunc());
    set(face, "boundingBoxY1", p1.1.min(p2.1).trunc());
    set(face, "boundingBoxX2", p1.0.max(p2.0).trunc());
    set(face, "boundingBoxY2", p1.1.max(p2.1).trunc());
    set(face, "imageWidth", width);
    set(face, "imageHeight", height);
}

/// `transformOcrBoundingBox`: the four corners on the edited photo, as fractions of its sides.
pub fn ocr_box(item: &mut serde_json::Map<String, Value>, edits: &Edits, image: (f64, f64)) {
    if edits.0.is_empty() {
        return;
    }
    let n = |k: &str| item.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    let points: Vec<(f64, f64)> =
        (1..=4).map(|i| (n(&format!("x{i}")) * image.0, n(&format!("y{i}")) * image.1)).collect();
    let (moved, width, height) = transform_points(&points, edits, image, false);
    // the corners stay top left, top right, bottom right, bottom left.
    let rotation =
        edits.0.iter().find(|e| e["action"] == "rotate").and_then(|e| e["parameters"]["angle"].as_f64()).unwrap_or(0.0);
    let order: [usize; 4] = match rotation as i64 {
        90 => [3, 0, 1, 2],
        180 => [2, 3, 0, 1],
        270 => [1, 2, 3, 0],
        _ => [0, 1, 2, 3],
    };
    for (i, index) in order.iter().enumerate() {
        let (x, y) = moved[*index];
        item.insert(format!("x{}", i + 1), number(x / width));
        item.insert(format!("y{}", i + 1), number(y / height));
    }
}

/// `getForOcr` and `getForFaces`: the edits in storage order and the photo's size, `None` without exif.
pub async fn edits_and_size(
    db: &mut crate::db::Db,
    asset: uuid::Uuid,
) -> crate::error::ApiResult<Option<(Vec<Value>, (f64, f64))>> {
    let mut sql = crate::db::raw::Sql::default();
    let id = sql.param(asset);
    sql.push(&format!(
        r#"select json_build_object('edits', (select coalesce(json_agg(agg), '[]') from (select "asset_edit"."action", "asset_edit"."parameters" from "asset_edit" where "asset_edit"."assetId" = "asset"."id") as agg), 'width', "asset_exif"."exifImageWidth", 'height', "asset_exif"."exifImageHeight", 'orientation', "asset_exif"."orientation")::text from "asset" inner join "asset_exif" on "asset_exif"."assetId" = "asset"."id" where "asset"."id" = {id}::uuid"#
    ));
    let Some(text) = sql.text(db).await? else { return Ok(None) };
    let row: Value = serde_json::from_str(&text).map_err(crate::error::ApiError::internal)?;
    let size = dimensions(row["width"].as_f64(), row["height"].as_f64(), row["orientation"].as_str());
    Ok(Some((row["edits"].as_array().cloned().unwrap_or_default(), size)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn moves_points_like_gallery() {
        let edits = [
            json!({ "action": "crop", "parameters": { "x": 10, "y": 20, "width": 100, "height": 50 } }),
            json!({ "action": "rotate", "parameters": { "angle": 90 } }),
        ];
        let (points, w, h) = transform_points(&[(10.0, 20.0), (110.0, 70.0)], &Edits(&edits), (200.0, 100.0), false);
        assert_eq!((w, h), (50.0, 100.0));
        assert!((points[0].0 - 50.0).abs() < 1e-9 && points[0].1.abs() < 1e-9);
        let (back, _, _) = transform_points(&points, &Edits(&edits), (50.0, 100.0), true);
        assert!((back[0].0 - 10.0).abs() < 1e-9 && (back[0].1 - 20.0).abs() < 1e-9);
    }
}
