//! The drawing of an [`InlinePresentation`]: what an agent puts in a conversational answer
//! (a chart, a table, a graph, a drawing, a page, an image or a scene reference) without
//! writing a module.
//!
//! Charts, graphs and drawings are pure SVG strings built here, from the typed and already
//! validated block: the agent never supplies markup, only numbers, short texts and colours
//! from a closed list ([`Tint`]). Every text is escaped, every colour is a theme variable or
//! a fixed palette entry, so nothing in a block can carry a script, a link or a reference.
//!
//! A table is a Leptos `<table>` of plain text cells.
//! Image references fall back to text here; a scene is lent at render time by an optional
//! [`super::SceneHost`]. The host owns its identity across bubble rebuilds and eviction.
//!
//! A page is the only kind that carries HTML. It is NEVER mounted on replay: the person
//! clicks « Ouvrir », and only then the page is served in the same opaque, network-less
//! sandbox as a module page ([`super::html::sandbox_artifact`]: host CSP, link guard, relay,
//! `sandbox="allow-scripts"` without `allow-same-origin`).

use std::collections::{BTreeMap, HashMap};

use leptos::prelude::*;
use this_descriptor::presentation::{
    ChartSeries, ChartStyle, GraphEdge, GraphNode, InlineContent, InlinePresentation, Shape,
    TableCell, Tint,
};

use super::style::class;

/// Height of the plot area of a chart, in px.
const CHART_PLOT: f64 = 180.0;
/// Room above a chart for the legend and the maximum label, in px.
const CHART_TOP: f64 = 22.0;
/// Room under a chart for the category labels, in px.
const CHART_BOTTOM: f64 = 22.0;
/// Side padding, in px.
const PAD: f64 = 8.0;
/// A figure is never narrower than this, in px.
const MIN_WIDTH: f64 = 240.0;
/// Size of a graph node box, in px.
const NODE_W: f64 = 128.0;
const NODE_H: f64 = 30.0;
/// Characters of a node label or a category label kept in the drawing.
const NODE_CHARS: usize = 18;
const AXIS_CHARS: usize = 10;

/// The palette given to series and graph groups, in order. Mid-lightness hues that read on
/// a light and on a dark background.
const PALETTE: [Tint; 7] = [
    Tint::Accent,
    Tint::Orange,
    Tint::Green,
    Tint::Purple,
    Tint::Red,
    Tint::Blue,
    Tint::Yellow,
];

/// The CSS colour of a tint: a theme variable for the roles, a fixed hue for the palette.
pub fn tint(t: Tint) -> &'static str {
    match t {
        Tint::Accent => "var(--vw-accent, var(--accent, currentColor))",
        Tint::Muted => "var(--vw-muted, var(--muted, currentColor))",
        Tint::Line => "var(--vw-line, var(--line, currentColor))",
        Tint::Text => "var(--vw-ink, currentColor)",
        Tint::Red => "hsl(0 72% 56%)",
        Tint::Orange => "hsl(28 90% 55%)",
        Tint::Yellow => "hsl(45 93% 50%)",
        Tint::Green => "hsl(142 60% 42%)",
        Tint::Blue => "hsl(214 85% 56%)",
        Tint::Purple => "hsl(270 65% 62%)",
        Tint::None => "none",
    }
}

fn palette(i: usize) -> &'static str {
    tint(PALETTE[i % PALETTE.len()])
}

/// Escape a text for an SVG text node or a quoted attribute.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn num(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_owned();
    }
    let r = (v * 10.0).round() / 10.0;
    if r.fract() == 0.0 {
        format!("{}", r as i64)
    } else {
        format!("{r}")
    }
}

fn shown(v: f64) -> String {
    let r = (v * 100.0).round() / 100.0;
    if r.fract() == 0.0 {
        format!("{}", r as i64)
    } else {
        format!("{r}")
    }
}

fn open_svg(width: f64, height: f64, title: Option<&str>, kind: &str) -> String {
    let label = title.map(escape).unwrap_or_default();
    format!(
        r#"<svg class="{svg_class}" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}" role="group" aria-label="{label}" data-inline-kind="{kind}" style="max-width:100%;height:auto;font-family:inherit">"#,
        w = num(width),
        h = num(height),
        svg_class = class::INLINE_SVG,
    )
}

/// Draw a chart: several series over shared category labels, as grouped bars or lines.
/// Scale from `min(0, min)` to `max(0, max)`: the baseline is the zero line.
pub fn svg_chart(
    style: ChartStyle,
    labels: &[String],
    series: &[ChartSeries],
    title: Option<&str>,
) -> String {
    let points = series
        .iter()
        .map(|s| s.values.len())
        .max()
        .unwrap_or(0)
        .max(labels.len());
    if points == 0 || series.is_empty() {
        return String::new();
    }
    let n = series.len() as f64;
    let step = match style {
        ChartStyle::Bar => (n * 12.0 + 10.0).max(28.0),
        ChartStyle::Line => 36.0,
    };
    let width = (points as f64 * step + 2.0 * PAD).max(MIN_WIDTH);
    let height = CHART_TOP + CHART_PLOT + CHART_BOTTOM;
    let values = series.iter().flat_map(|s| s.values.iter().copied());
    let lo = values.clone().fold(0.0_f64, f64::min);
    let mut hi = values.fold(0.0_f64, f64::max);
    if hi <= lo {
        hi = lo + 1.0;
    }
    let y = |v: f64| CHART_TOP + (hi - v) / (hi - lo) * CHART_PLOT;
    let zero = y(0.0);
    let x = |i: usize| PAD + step * (i as f64 + 0.5);

    let mut svg = open_svg(width, height, title, "chart");
    // Legend: only when there is more than one series to tell apart.
    if series.len() > 1 {
        let mut at = PAD;
        for (k, s) in series.iter().enumerate() {
            let name = escape(&clip(&s.name, 16));
            svg.push_str(&format!(
                r#"<rect x="{x}" y="4" width="10" height="10" rx="2" style="fill:{c}"/><text x="{t}" y="13" style="fill:{ink};font-size:11px">{name}</text>"#,
                x = num(at),
                t = num(at + 14.0),
                c = palette(k),
                ink = tint(Tint::Text),
            ));
            at += 14.0 + 7.0 * s.name.chars().count().min(16) as f64 + 12.0;
        }
    }
    svg.push_str(&format!(
        r#"<line x1="0" y1="{z}" x2="{w}" y2="{z}" style="stroke:{c};stroke-width:1"/>"#,
        z = num(zero),
        w = num(width),
        c = tint(Tint::Line),
    ));
    svg.push_str(&format!(
        r#"<text x="{w}" y="{y}" text-anchor="end" style="fill:{c};font-size:10px">{t}</text>"#,
        w = num(width - PAD),
        y = num(CHART_TOP - 2.0),
        c = tint(Tint::Muted),
        t = shown(hi.max(0.0)),
    ));
    match style {
        ChartStyle::Bar => {
            let bar = ((step - 10.0) / n).max(2.0);
            for (k, s) in series.iter().enumerate() {
                for (i, v) in s.values.iter().enumerate() {
                    let (top, bottom) = if *v >= 0.0 {
                        (y(*v), zero)
                    } else {
                        (zero, y(*v))
                    };
                    let left = x(i) - step / 2.0 + 5.0 + bar * k as f64;
                    svg.push_str(&format!(
                        r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="1.5" style="fill:{c}"><title>{t}</title></rect>"#,
                        x = num(left),
                        y = num(top),
                        w = num((bar - 1.0).max(1.0)),
                        h = num((bottom - top).max(1.0)),
                        c = palette(k),
                        t = escape(&format!(
                            "{} · {} : {}",
                            s.name,
                            labels.get(i).map(String::as_str).unwrap_or(""),
                            shown(*v)
                        )),
                    ));
                }
            }
        }
        ChartStyle::Line => {
            for (k, s) in series.iter().enumerate() {
                if s.values.is_empty() {
                    continue;
                }
                let d: Vec<String> = s
                    .values
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        format!(
                            "{}{} {}",
                            if i == 0 { "M" } else { "L" },
                            num(x(i)),
                            num(y(*v))
                        )
                    })
                    .collect();
                svg.push_str(&format!(
                    r#"<path d="{}" style="fill:none;stroke:{};stroke-width:2;stroke-linejoin:round;stroke-linecap:round"/>"#,
                    d.join(" "),
                    palette(k),
                ));
                for (i, v) in s.values.iter().enumerate() {
                    svg.push_str(&format!(
                        r#"<circle cx="{}" cy="{}" r="3" style="fill:{}"><title>{}</title></circle>"#,
                        num(x(i)),
                        num(y(*v)),
                        palette(k),
                        escape(&format!(
                            "{} · {} : {}",
                            s.name,
                            labels.get(i).map(String::as_str).unwrap_or(""),
                            shown(*v)
                        )),
                    ));
                }
            }
        }
    }
    for (i, label) in labels.iter().enumerate() {
        svg.push_str(&format!(
            r#"<text x="{x}" y="{y}" text-anchor="middle" style="fill:{c};font-size:10px">{t}</text>"#,
            x = num(x(i)),
            y = num(height - 6.0),
            c = tint(Tint::Muted),
            t = escape(&clip(label, AXIS_CHARS)),
        ));
    }
    svg.push_str("</svg>");
    svg
}

/// Layers of a directed acyclic graph (longest path from a source), or `None` when the
/// graph has a cycle: it is then drawn on a circle.
fn layers(nodes: &[GraphNode], edges: &[GraphEdge]) -> Option<Vec<usize>> {
    let index: HashMap<&str, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();
    let mut indegree = vec![0usize; nodes.len()];
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
    for e in edges {
        if let (Some(&a), Some(&b)) = (index.get(e.from.as_str()), index.get(e.to.as_str())) {
            out[a].push(b);
            indegree[b] += 1;
        }
    }
    let mut layer = vec![0usize; nodes.len()];
    let mut ready: Vec<usize> = (0..nodes.len()).filter(|&i| indegree[i] == 0).collect();
    ready.reverse();
    let mut seen = 0;
    while let Some(a) = ready.pop() {
        seen += 1;
        for &b in &out[a] {
            layer[b] = layer[b].max(layer[a] + 1);
            indegree[b] -= 1;
            if indegree[b] == 0 {
                ready.push(b);
            }
        }
    }
    (seen == nodes.len()).then_some(layer)
}

/// Where the segment from the centre of a node box towards `(dx, dy)` leaves the box.
fn border(dx: f64, dy: f64) -> f64 {
    let tx = if dx.abs() > f64::EPSILON {
        (NODE_W / 2.0) / dx.abs()
    } else {
        f64::INFINITY
    };
    let ty = if dy.abs() > f64::EPSILON {
        (NODE_H / 2.0) / dy.abs()
    } else {
        f64::INFINITY
    };
    tx.min(ty).min(1.0)
}

/// Draw a graph with a deterministic layout: layered left to right when it is directed and
/// acyclic, on a circle otherwise. Nodes are boxes coloured by group; edges are segments
/// (with an arrowhead when directed). Edges naming an unknown node are skipped.
pub fn svg_graph(
    directed: bool,
    nodes: &[GraphNode],
    edges: &[GraphEdge],
    title: Option<&str>,
) -> String {
    if nodes.is_empty() {
        return String::new();
    }
    let layered = if directed { layers(nodes, edges) } else { None };
    let mut centre = vec![(0.0, 0.0); nodes.len()];
    let (width, height) = if let Some(layer) = layered {
        let mut per: BTreeMap<usize, usize> = BTreeMap::new();
        for (i, l) in layer.iter().enumerate() {
            let row = per.entry(*l).or_default();
            centre[i] = (
                PAD + NODE_W / 2.0 + *l as f64 * (NODE_W + 48.0),
                PAD + NODE_H / 2.0 + *row as f64 * (NODE_H + 22.0),
            );
            *row += 1;
        }
        let cols = per.len().max(1) as f64;
        let rows = per.values().copied().max().unwrap_or(1) as f64;
        (
            2.0 * PAD + cols * NODE_W + (cols - 1.0) * 48.0,
            2.0 * PAD + rows * NODE_H + (rows - 1.0) * 22.0,
        )
    } else if nodes.len() == 1 {
        centre[0] = (PAD + NODE_W / 2.0, PAD + NODE_H / 2.0);
        (2.0 * PAD + NODE_W, 2.0 * PAD + NODE_H)
    } else {
        let n = nodes.len() as f64;
        // Room for each box along the circle.
        let r = (n * (NODE_H + 18.0) / std::f64::consts::TAU)
            .max(n * NODE_W / 9.0)
            .max(70.0);
        let (cx, cy) = (PAD + NODE_W / 2.0 + r, PAD + NODE_H / 2.0 + r);
        for (i, c) in centre.iter_mut().enumerate() {
            let a = -std::f64::consts::FRAC_PI_2 + std::f64::consts::TAU * i as f64 / n;
            *c = (cx + r * a.cos(), cy + r * a.sin());
        }
        (2.0 * (PAD + r) + NODE_W, 2.0 * (PAD + r) + NODE_H)
    };

    let mut groups: Vec<&str> = Vec::new();
    for n in nodes {
        if let Some(g) = n.group.as_deref() {
            if !groups.contains(&g) {
                groups.push(g);
            }
        }
    }
    let index: HashMap<&str, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();

    let mut svg = open_svg(width, height, title, "graph");
    let line = tint(Tint::Muted);
    for e in edges {
        let (Some(&a), Some(&b)) = (index.get(e.from.as_str()), index.get(e.to.as_str())) else {
            continue;
        };
        if a == b {
            continue;
        }
        let ((x1, y1), (x2, y2)) = (centre[a], centre[b]);
        let (dx, dy) = (x2 - x1, y2 - y1);
        let (s, t) = (border(dx, dy), 1.0 - border(-dx, -dy));
        let (ax, ay) = (x1 + dx * s, y1 + dy * s);
        let (bx, by) = (x1 + dx * t, y1 + dy * t);
        svg.push_str(&format!(
            r#"<line x1="{}" y1="{}" x2="{}" y2="{}" style="stroke:{line};stroke-width:1.4"/>"#,
            num(ax),
            num(ay),
            num(bx),
            num(by),
        ));
        if directed {
            let len = (dx * dx + dy * dy).sqrt().max(1.0);
            let (ux, uy) = (dx / len, dy / len);
            let (px, py) = (-uy, ux);
            svg.push_str(&format!(
                r#"<polygon points="{},{} {},{} {},{}" style="fill:{line}"/>"#,
                num(bx),
                num(by),
                num(bx - 8.0 * ux + 4.0 * px),
                num(by - 8.0 * uy + 4.0 * py),
                num(bx - 8.0 * ux - 4.0 * px),
                num(by - 8.0 * uy - 4.0 * py),
            ));
        }
        if let Some(label) = e.label.as_deref() {
            svg.push_str(&format!(
                r#"<text x="{}" y="{}" text-anchor="middle" style="fill:{};font-size:10px">{}</text>"#,
                num((ax + bx) / 2.0),
                num((ay + by) / 2.0 - 3.0),
                tint(Tint::Muted),
                escape(&clip(label, NODE_CHARS)),
            ));
        }
    }
    for (i, n) in nodes.iter().enumerate() {
        let (x, y) = centre[i];
        let colour = n
            .group
            .as_deref()
            .and_then(|g| groups.iter().position(|h| *h == g))
            .map(palette)
            .unwrap_or_else(|| tint(Tint::Accent));
        let label = n.label.as_deref().unwrap_or(&n.id);
        svg.push_str(&format!(
            r#"<g><title>{full}</title><rect x="{x}" y="{y}" width="{w}" height="{h}" rx="7" style="fill:var(--vw-card, transparent);stroke:{colour};stroke-width:1.6"/><text x="{tx}" y="{ty}" text-anchor="middle" dominant-baseline="central" style="fill:{ink};font-size:12px">{text}</text></g>"#,
            full = escape(label),
            x = num(x - NODE_W / 2.0),
            y = num(y - NODE_H / 2.0),
            w = num(NODE_W),
            h = num(NODE_H),
            tx = num(x),
            ty = num(y),
            ink = tint(Tint::Text),
            text = escape(&clip(label, NODE_CHARS)),
        ));
    }
    svg.push_str("</svg>");
    svg
}

fn paint(fill: Tint, stroke: Option<Tint>) -> String {
    match stroke {
        Some(s) => format!("fill:{};stroke:{};stroke-width:1.5", tint(fill), tint(s)),
        None => format!("fill:{}", tint(fill)),
    }
}

/// Draw a canvas of shapes in its own coordinate system (`0 0 width height`).
pub fn svg_drawing(width: f64, height: f64, shapes: &[Shape], title: Option<&str>) -> String {
    let mut svg = open_svg(width, height, title, "drawing");
    for shape in shapes {
        let part = match shape {
            Shape::Rect {
                x,
                y,
                width,
                height,
                fill,
                stroke,
            } => format!(
                r#"<rect x="{}" y="{}" width="{}" height="{}" style="{}"/>"#,
                num(*x),
                num(*y),
                num(*width),
                num(*height),
                paint(*fill, *stroke)
            ),
            Shape::Circle {
                cx,
                cy,
                r,
                fill,
                stroke,
            } => format!(
                r#"<circle cx="{}" cy="{}" r="{}" style="{}"/>"#,
                num(*cx),
                num(*cy),
                num(*r),
                paint(*fill, *stroke)
            ),
            Shape::Ellipse {
                cx,
                cy,
                rx,
                ry,
                fill,
                stroke,
            } => format!(
                r#"<ellipse cx="{}" cy="{}" rx="{}" ry="{}" style="{}"/>"#,
                num(*cx),
                num(*cy),
                num(*rx),
                num(*ry),
                paint(*fill, *stroke)
            ),
            Shape::Line {
                x1,
                y1,
                x2,
                y2,
                stroke,
            } => format!(
                r#"<line x1="{}" y1="{}" x2="{}" y2="{}" style="stroke:{};stroke-width:2;stroke-linecap:round"/>"#,
                num(*x1),
                num(*y1),
                num(*x2),
                num(*y2),
                tint(*stroke)
            ),
            Shape::Polyline {
                points,
                stroke,
                closed,
                fill,
            } => {
                let list: Vec<String> = points
                    .iter()
                    .map(|[x, y]| format!("{},{}", num(*x), num(*y)))
                    .collect();
                format!(
                    r#"<{tag} points="{}" style="fill:{};stroke:{};stroke-width:2;stroke-linejoin:round"/>"#,
                    list.join(" "),
                    tint(fill.unwrap_or(Tint::None)),
                    tint(*stroke),
                    tag = if *closed { "polygon" } else { "polyline" },
                )
            }
            Shape::Text {
                x,
                y,
                text,
                size,
                fill,
            } => format!(
                r#"<text x="{}" y="{}" style="fill:{};font-size:{}px">{}</text>"#,
                num(*x),
                num(*y),
                tint(*fill),
                num(size.unwrap_or(14.0)),
                escape(text)
            ),
        };
        svg.push_str(&part);
    }
    svg.push_str("</svg>");
    svg
}

/// The SVG of a figure kind, `None` for a table, page, image or host-lent scene.
pub fn svg(content: &InlineContent, title: Option<&str>) -> Option<String> {
    match content {
        InlineContent::Chart {
            style,
            labels,
            series,
        } => Some(svg_chart(*style, labels, series, title)),
        InlineContent::Graph {
            directed,
            nodes,
            edges,
        } => Some(svg_graph(*directed, nodes, edges, title)),
        InlineContent::Drawing {
            width,
            height,
            shapes,
        } => Some(svg_drawing(*width, *height, shapes, title)),
        InlineContent::Scene { .. } => None,
        InlineContent::Table { .. } | InlineContent::Page { .. } | InlineContent::Media { .. } => {
            None
        }
    }
}

/// The text of a table cell.
pub fn cell_text(cell: &TableCell) -> String {
    match cell {
        TableCell::Number(n) => shown(*n),
        TableCell::Text(t) => t.clone(),
    }
}

/// The exact document served for a page: the host CSP and link guard injected into the
/// agent's HTML, wrapped in the opaque relay. No WebAssembly, no network, no grant.
pub fn page_document(html: &str) -> Result<String, String> {
    super::html::sandbox_artifact(
        "inline.html",
        super::html::HtmlArtifact {
            bytes: html.as_bytes().to_vec(),
            webassembly: false,
        },
    )
    .map_err(|(_, why)| why)
}

fn kind_label(content: &InlineContent) -> &'static str {
    match content {
        InlineContent::Chart { .. } => "Graphique",
        InlineContent::Table { .. } => "Tableau",
        InlineContent::Graph { .. } => "Graphe",
        InlineContent::Drawing { .. } => "Dessin",
        InlineContent::Page { .. } => "Page",
        InlineContent::Scene { .. } => "Scène",
        InlineContent::Media { .. } => "Image",
    }
}

fn table(columns: Vec<String>, rows: Vec<Vec<TableCell>>) -> AnyView {
    let head = columns
        .into_iter()
        .map(|c| view! { <th scope="col">{c}</th> })
        .collect_view();
    let body = rows
        .into_iter()
        .map(|row| {
            let cells = row
                .into_iter()
                .map(|cell| {
                    let number = matches!(cell, TableCell::Number(_));
                    let text = cell_text(&cell);
                    view! { <td class=number.then_some(class::INLINE_NUMBER)>{text}</td> }
                })
                .collect_view();
            view! { <tr>{cells}</tr> }
        })
        .collect_view();
    view! {
        <div class=class::INLINE_SCROLL>
            <table class=class::INLINE_TABLE>
                <thead><tr>{head}</tr></thead>
                <tbody>{body}</tbody>
            </table>
        </div>
    }
    .into_any()
}

/// A page: its description, then an explicit « Ouvrir la page » that mounts the sandbox.
fn page(html: String, fallback: String, title: String) -> AnyView {
    let opened = RwSignal::new(None::<Result<String, String>>);
    #[cfg(target_arch = "wasm32")]
    on_cleanup(move || {
        if let Some(Some(Ok(url))) = opened.try_get_untracked() {
            let _ = web_sys::Url::revoke_object_url(&url);
        }
    });
    let open = move |_| {
        if opened.get_untracked().is_some() {
            return;
        }
        opened.set(Some(page_url(&html)));
    };
    view! {
        <p class=class::PRESENTATION_FALLBACK>{fallback}</p>
        {move || match opened.get() {
            None => view! {
                <button type="button" class=format!("{} {}", class::BUTTON, class::PRESENTATION_OPEN)
                    on:click=open.clone()>"Ouvrir la page"</button>
            }.into_any(),
            Some(Err(why)) => view! {
                <p class=class::PRESENTATION_RESULT role="status">{format!("Page refusée : {why}")}</p>
            }.into_any(),
            Some(Ok(url)) => view! {
                <iframe class=class::INLINE_PAGE sandbox=super::html::SANDBOX src=url
                    title=title.clone() referrerpolicy="no-referrer"></iframe>
            }.into_any(),
        }}
    }
    .into_any()
}

/// The `blob:` URL of the sandboxed page. Outside a browser there is nothing to mount.
fn page_url(html: &str) -> Result<String, String> {
    let document = page_document(html)?;
    #[cfg(target_arch = "wasm32")]
    {
        let parts = js_sys::Array::new();
        parts.push(&js_sys::Uint8Array::from(document.as_bytes()));
        let opts = web_sys::BlobPropertyBag::new();
        opts.set_type("text/html;charset=utf-8");
        web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts)
            .and_then(|b| web_sys::Url::create_object_url_with_blob(&b))
            .map_err(|_| "impossible de créer le Blob".to_owned())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = document;
        Err("aucun navigateur pour monter la page".to_owned())
    }
}

/// The view of an inline presentation. Figures and tables are drawn at once: they are
/// data, not code. A page waits for a click; an optional SceneHost lends a scene at render
/// time. Its live identity belongs to the host, not to this rebuildable bubble.
pub fn render(inline: InlinePresentation) -> AnyView {
    let kind = kind_label(&inline.content);
    let title = inline.title.clone();
    let heading = title
        .clone()
        .map(|t| view! { <p class=class::INLINE_TITLE>{t}</p> });
    let body = match inline.content {
        InlineContent::Table { columns, rows } => table(columns, rows),
        InlineContent::Page { html } => page(
            html,
            inline.fallback,
            title.unwrap_or_else(|| "Page de l'agent".to_owned()),
        ),
        InlineContent::Scene { scene, alt } => {
            if let Some(host) = use_context::<super::SceneHost>() {
                let reference = super::SceneReference { scene, alt, title };
                let drawn = host.render.run(reference);
                view! {
                    <div class=class::INLINE_SCENE role="group" aria-label=inline.fallback>{drawn}</div>
                }.into_any()
            } else {
                view! { <p class=class::INLINE_TITLE>{inline.fallback}</p> }.into_any()
            }
        }
        // The image bytes live in the host's blob store, which this shared renderer does not
        // reach. The host draws it from the reference; here the plain-text fallback is shown.
        InlineContent::Media { .. } => {
            view! { <p class=class::INLINE_TITLE>{inline.fallback}</p> }.into_any()
        }
        content => {
            let drawn = svg(&content, title.as_deref()).unwrap_or_default();
            view! { <div class=class::INLINE_SCROLL inner_html=drawn></div> }.into_any()
        }
    };
    view! {
        <section class=format!("{} {}", class::PRESENTATION, class::INLINE)
            aria-label=kind data-inline-kind=kind>
            {heading}
            {body}
        </section>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(name: &str, values: &[f64]) -> ChartSeries {
        ChartSeries {
            name: name.into(),
            values: values.to_vec(),
        }
    }

    fn node(id: &str, group: Option<&str>) -> GraphNode {
        GraphNode {
            id: id.into(),
            label: None,
            group: group.map(Into::into),
        }
    }

    fn edge(from: &str, to: &str) -> GraphEdge {
        GraphEdge {
            from: from.into(),
            to: to.into(),
            label: None,
        }
    }

    #[test]
    fn two_bar_series_are_one_rect_per_value_plus_a_legend() {
        let labels: Vec<String> = ["jan", "fév", "mar"].map(String::from).to_vec();
        let svg = svg_chart(
            ChartStyle::Bar,
            &labels,
            &[
                series("a", &[1.0, 2.0, 3.0]),
                series("b", &[3.0, -1.0, 0.5]),
            ],
            Some("Ventes"),
        );
        // 6 bars + 2 legend swatches.
        assert_eq!(svg.matches("<rect").count(), 8);
        assert!(svg.contains("jan") && svg.contains("fév"));
        assert!(svg.contains(r#"aria-label="Ventes""#));
        assert!(!svg.contains("NaN") && !svg.contains("inf"));
    }

    #[test]
    fn line_series_are_one_path_each() {
        let svg = svg_chart(
            ChartStyle::Line,
            &[],
            &[series("a", &[1.0, 2.0]), series("b", &[0.0, 0.0])],
            None,
        );
        assert_eq!(svg.matches("<path").count(), 2);
        assert_eq!(svg.matches("<circle").count(), 4);
    }

    #[test]
    fn an_empty_chart_or_graph_draws_nothing() {
        assert!(svg_chart(ChartStyle::Bar, &[], &[], None).is_empty());
        assert!(svg_graph(true, &[], &[], None).is_empty());
    }

    #[test]
    fn every_text_is_escaped_and_nothing_links_out() {
        let evil = "<script>alert(1)</script>\"'&";
        let labels = vec![evil.to_owned()];
        let chart = svg_chart(
            ChartStyle::Bar,
            &labels,
            &[series(evil, &[1.0])],
            Some(evil),
        );
        let graph = svg_graph(
            false,
            &[GraphNode {
                id: "x".into(),
                label: Some(evil.into()),
                group: Some(evil.into()),
            }],
            &[],
            Some(evil),
        );
        let drawing = svg_drawing(
            100.0,
            100.0,
            &[Shape::Text {
                x: 1.0,
                y: 1.0,
                text: evil.into(),
                size: None,
                fill: Tint::Text,
            }],
            Some(evil),
        );
        for svg in [chart, graph, drawing] {
            assert!(!svg.contains("<script"), "{svg}");
            assert!(!svg.contains("href"), "{svg}");
            assert!(svg.contains("&lt;script&gt;"), "{svg}");
            assert!(!svg.contains("'&"), "{svg}");
        }
    }

    #[test]
    fn a_directed_acyclic_graph_is_layered_left_to_right() {
        let nodes = [node("a", None), node("b", Some("g")), node("c", Some("g"))];
        let svg = svg_graph(true, &nodes, &[edge("a", "b"), edge("b", "c")], None);
        // Three columns: width = 2*8 + 3*128 + 2*48.
        assert!(svg.contains(r#"width="496""#), "{svg}");
        assert_eq!(svg.matches("<polygon").count(), 2);
        assert_eq!(svg.matches("<line").count(), 2);
    }

    #[test]
    fn a_cycle_or_an_undirected_graph_goes_on_a_circle_without_arrows() {
        let nodes = [node("a", None), node("b", None), node("c", None)];
        let cyclic = svg_graph(
            true,
            &nodes,
            &[edge("a", "b"), edge("b", "c"), edge("c", "a")],
            None,
        );
        assert_eq!(cyclic.matches("<g>").count(), 3);
        let plain = svg_graph(false, &nodes, &[edge("a", "b"), edge("a", "zzz")], None);
        assert_eq!(plain.matches("<polygon").count(), 0);
        // The edge naming an unknown node is skipped.
        assert_eq!(plain.matches("<line").count(), 1);
    }

    #[test]
    fn a_drawing_uses_only_theme_variables_and_the_palette() {
        let svg = svg_drawing(
            200.0,
            100.0,
            &[
                Shape::Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 10.0,
                    height: 10.0,
                    fill: Tint::Red,
                    stroke: Some(Tint::Line),
                },
                Shape::Polyline {
                    points: vec![[0.0, 0.0], [5.0, 5.0], [9.0, 0.0]],
                    stroke: Tint::Accent,
                    closed: true,
                    fill: None,
                },
            ],
            None,
        );
        assert!(svg.contains("<polygon"));
        assert!(svg.contains("var(--vw-line"));
        assert!(svg.contains("hsl(0 72% 56%)"));
        assert!(!svg.contains('#'));
        assert!(svg.contains(r#"viewBox="0 0 200 100""#));
    }

    #[test]
    fn a_page_is_served_in_the_relay_with_the_host_policy() {
        let doc = page_document("<p>bonjour</p><script>fetch('https://x.test')</script>").unwrap();
        assert!(doc.contains("connect-src 'none'"));
        assert!(doc.contains("frame-src blob:"));
        // The agent's markup is quoted inside the relay, never live in it.
        assert!(!doc.contains("<p>bonjour</p>"));
        assert_eq!(doc.matches("<script>").count(), 1);
    }

    fn scene_presentation(title: Option<String>) -> InlinePresentation {
        InlinePresentation::new(
            "scene:1",
            title,
            InlineContent::Scene {
                scene: "atelier.dragon-1_2".into(),
                alt: "Dragon vivant".into(),
            },
            "Résumé <script>inerte</script>",
        )
    }

    #[test]
    fn scene_without_host_renders_only_plain_text_fallback() {
        Owner::new().with(|| {
            let html = render(scene_presentation(Some("Titre".into()))).to_html();
            assert!(html.contains("Scène"));
            assert!(html.contains("Titre"));
            assert!(html.contains("Résumé &lt;script&gt;inerte&lt;/script&gt;"));
            assert!(!html.contains("<script>"));
            assert!(!html.contains(class::INLINE_SCENE));
            assert!(!html.contains("atelier.dragon-1_2"));
            assert!(!html.contains("Dragon vivant"));
            assert!(svg(&scene_presentation(None).content, None).is_none());
        });
    }

    #[test]
    fn scene_host_receives_exact_reference_at_each_render_and_fallback_names_the_view() {
        use super::super::{SceneHost, SceneReference};
        use std::sync::{Arc, Mutex};
        let received = Arc::new(Mutex::new(Vec::new()));
        Owner::new().with(|| {
            provide_context(SceneHost::new(Callback::new({
                let received = received.clone();
                move |reference: SceneReference| {
                    received.lock().unwrap().push(reference);
                    view! { <span>"vue prêtée"</span> }.into_any()
                }
            })));
            let inline = scene_presentation(Some("Titre exact".into()));
            // Constructing and decoding data never asks the host to render it.
            let json = serde_json::to_value(&inline).unwrap();
            let decoded = this_descriptor::presentation::PresentationBlock::from_value(json);
            assert!(matches!(
                decoded,
                this_descriptor::presentation::PresentationBlock::Inline(_)
            ));
            assert!(received.lock().unwrap().is_empty());
            for title in [Some("Titre exact".to_owned()), None] {
                let html = render(scene_presentation(title.clone())).to_html();
                assert!(html.contains(class::INLINE_SCENE));
                assert!(html.contains("vue prêtée"));
                assert!(html.contains(r#"role="group""#));
                assert!(html.contains(r#"aria-label="Résumé &lt;script&gt;inerte&lt;/script&gt;"#));
                assert!(!html.contains("<script>"));
                assert_eq!(
                    received.lock().unwrap().last(),
                    Some(&SceneReference {
                        scene: "atelier.dragon-1_2".into(),
                        alt: "Dragon vivant".into(),
                        title,
                    })
                );
            }
            assert_eq!(received.lock().unwrap().len(), 2);
        });
    }

    #[test]
    fn rendering_draws_figures_and_tables_but_never_mounts_a_page() {
        use this_descriptor::presentation::InlinePresentation;
        let owner = Owner::new();
        owner.with(|| {
            let table = InlinePresentation::new(
                "t",
                Some("Stock".into()),
                InlineContent::Table {
                    columns: vec!["nom".into(), "qté".into()],
                    rows: vec![vec![
                        TableCell::Text("<b>vis</b>".into()),
                        TableCell::Number(3.0),
                    ]],
                },
                "un tableau",
            );
            let html = render(table).to_html();
            assert!(html.contains("<table"));
            assert!(html.contains("&lt;b&gt;vis&lt;/b&gt;"));
            assert!(html.contains(class::INLINE_NUMBER));

            let page = InlinePresentation::new(
                "p",
                None,
                InlineContent::Page {
                    html: "<p>hi</p>".into(),
                },
                "une page de démonstration",
            );
            let html = render(page).to_html();
            assert!(html.contains("Ouvrir la page"));
            assert!(html.contains("une page de démonstration"));
            assert!(!html.contains("<iframe"));

            let chart = InlinePresentation::new(
                "c",
                None,
                InlineContent::Chart {
                    style: ChartStyle::Bar,
                    labels: vec!["a".into()],
                    series: vec![series("s", &[2.0])],
                },
                "un graphique",
            );
            assert!(render(chart).to_html().contains("<svg"));
        });
    }
}
