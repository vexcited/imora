//! html-to-text's `tableToString` for data tables, with the javascript array semantics its odd spans rely on.

use std::collections::HashMap;

use super::{
    Error,
    builder::TableCell,
    js::{len16, number_to_string, pad_end},
};

/// how deep `getOrInitOffset` may recurse, v8 runs out of stack somewhere between 7500 and 9000 frames.
const MAX_OFFSET_DEPTH: usize = 8000;

#[derive(Clone, PartialEq)]
enum Key {
    Index(usize),
    Prop(String),
}

/// a property key, `undefined` included.
fn key(value: Option<f64>) -> Key {
    match value {
        Some(v) if v.fract() == 0.0 && (0.0..4_294_967_295.0).contains(&v) => Key::Index(v as usize),
        Some(v) => Key::Prop(number_to_string(v)),
        None => Key::Prop("undefined".to_string()),
    }
}

/// a sparse javascript array, integer indices count towards `length` and anything else is a plain property.
struct JsArray<T> {
    items: Vec<Option<T>>,
    props: HashMap<String, Option<T>>,
}

impl<T: Clone> JsArray<T> {
    fn new() -> Self {
        Self { items: Vec::new(), props: HashMap::new() }
    }

    fn len(&self) -> usize {
        self.items.len()
    }

    fn get(&self, key: &Key) -> Option<T> {
        match key {
            Key::Index(i) => self.items.get(*i).cloned().flatten(),
            Key::Prop(name) => self.props.get(name).cloned().flatten(),
        }
    }

    fn set(&mut self, key: &Key, value: Option<T>) {
        match key {
            Key::Index(i) => {
                if *i >= self.items.len() {
                    self.items.resize(*i + 1, None);
                }
                self.items[*i] = value;
            }
            Key::Prop(name) => {
                self.props.insert(name.clone(), value);
            }
        }
    }
}

/// `getRow`, rows only ever sit at integer indices.
fn get_row(matrix: &mut Vec<JsArray<usize>>, j: usize) -> &mut JsArray<usize> {
    if j >= matrix.len() {
        matrix.resize_with(j + 1, JsArray::new);
    }
    &mut matrix[j]
}

/// `getOrInitOffset`, an index that never reaches 0 recurses until the stack overflows.
fn get_or_init_offset(offsets: &mut JsArray<f64>, index: f64) -> Result<f64, Error> {
    let mut chain = Vec::new();
    let mut current = index;
    let mut value = loop {
        if let Some(value) = offsets.get(&key(Some(current))) {
            break value;
        }
        if current == 0.0 {
            offsets.set(&key(Some(0.0)), Some(0.0));
            break 0.0;
        }
        chain.push(current);
        if chain.len() > MAX_OFFSET_DEPTH {
            return Err(Error::StackOverflow);
        }
        current -= 1.0;
    };
    for index in chain.into_iter().rev() {
        value += 1.0;
        offsets.set(&key(Some(index)), Some(value));
    }
    Ok(value)
}

/// `updateOffset`.
fn update_offset(offsets: &mut JsArray<f64>, base: f64, span: f64, value: f64) -> Result<(), Error> {
    let end = get_or_init_offset(offsets, base + span)?;
    let start = get_or_init_offset(offsets, base)? + value;
    offsets.set(&key(Some(base + span)), Some(end.max(start)));
    Ok(())
}

/// `tableToString(tableRows, 0, 3)`.
pub fn table_to_string(table_rows: Vec<Vec<TableCell>>) -> Result<String, Error> {
    struct Cell {
        colspan: f64,
        rowspan: f64,
        lines: Vec<String>,
        rendered: bool,
    }
    let (row_spacing, col_spacing) = (0.0, 3.0);
    let mut cells: Vec<Cell> = Vec::new();
    let mut layout: Vec<JsArray<usize>> = Vec::new();
    let mut col_number = 0;
    let row_number = table_rows.len();
    let mut row_offsets = JsArray::new();
    row_offsets.set(&Key::Index(0), Some(0.0));

    for (j, row) in table_rows.into_iter().enumerate() {
        get_row(&mut layout, j);
        let mut x = 0.0;
        for cell in row {
            // spans this large overflow v8's stack once their offsets are computed.
            if cell.colspan > MAX_OFFSET_DEPTH as f64 || cell.rowspan > MAX_OFFSET_DEPTH as f64 {
                return Err(Error::StackOverflow);
            }
            let id = cells.len();
            while layout[j].get(&key(Some(x))).is_some() {
                x += 1.0;
            }
            // `putCellIntoLayout`.
            let mut r = 0;
            while (r as f64) < cell.rowspan {
                let layout_row = get_row(&mut layout, j + r);
                let mut c = 0.0;
                while c < cell.colspan {
                    layout_row.set(&key(Some(x + c)), Some(id));
                    c += 1.0;
                }
                r += 1;
            }
            x += cell.colspan;
            let lines: Vec<String> = cell.text.split('\n').map(str::to_string).collect();
            update_offset(&mut row_offsets, j as f64, cell.rowspan, lines.len() as f64 + row_spacing)?;
            cells.push(Cell { colspan: cell.colspan, rowspan: cell.rowspan, lines, rendered: false });
        }
        col_number = col_number.max(layout[j].len());
    }

    // `transposeInPlace`.
    for i in 0..row_number.max(col_number) {
        get_row(&mut layout, i);
        for j in 0..i {
            let a = layout[i].get(&Key::Index(j));
            let b = layout[j].get(&Key::Index(i));
            if a.is_some() || b.is_some() {
                layout[i].set(&Key::Index(j), b);
                layout[j].set(&Key::Index(i), a);
            }
        }
    }

    let mut output_lines: JsArray<String> = JsArray::new();
    let mut col_offsets = JsArray::new();
    col_offsets.set(&Key::Index(0), Some(0.0));
    for (x, column) in layout.iter().take(col_number).enumerate() {
        let mut y = 0.0;
        let rows_in_this_column = row_number.min(column.len()) as f64;
        while y < rows_in_this_column {
            match column.get(&key(Some(y))) {
                Some(id) => {
                    if !cells[id].rendered {
                        let mut cell_width = 0;
                        let row_offset = row_offsets.get(&key(Some(y)));
                        for (j, line) in cells[id].lines.iter().enumerate() {
                            // `undefined + j` is NaN.
                            let line_offset = key(Some(row_offset.map_or(f64::NAN, |offset| offset + j as f64)));
                            let current = output_lines.get(&line_offset).unwrap_or_default();
                            let pad = col_offsets.get(&Key::Index(x)).unwrap_or(0.0);
                            output_lines.set(&line_offset, Some(format!("{}{line}", pad_end(&current, pad))));
                            cell_width = cell_width.max(len16(line));
                        }
                        let colspan = cells[id].colspan;
                        update_offset(&mut col_offsets, x as f64, colspan, cell_width as f64 + col_spacing)?;
                        cells[id].rendered = true;
                    }
                    y += cells[id].rowspan;
                }
                None => {
                    let line_offset = key(row_offsets.get(&key(Some(y))));
                    let current = output_lines.get(&line_offset).unwrap_or_default();
                    output_lines.set(&line_offset, Some(current));
                    y += 1.0;
                }
            }
        }
    }

    Ok(output_lines.items.into_iter().map(Option::unwrap_or_default).collect::<Vec<_>>().join("\n"))
}
