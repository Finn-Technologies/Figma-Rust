//! In-page JavaScript snippets executed inside the active Figma WebView.
//! Inspired by arximus88/figma-linux-next's Plugin API bridge (`window.figma`).

const PLUGIN_API_UNAVAILABLE: &str =
    r#""Figma Plugin API (window.figma) is unavailable. Open a Figma Design or FigJam file in the active tab.""#;

pub fn normalize_node_id(raw: &str) -> String {
    raw.trim().replace('-', ":")
}

pub fn whoami_script() -> String {
    format!(
        r#"(async function() {{
  const figma = window.figma;
  if (!figma) return {{ error: {PLUGIN_API_UNAVAILABLE} }};
  const user = figma.currentUser ? {{
    id: figma.currentUser.id || null,
    name: figma.currentUser.name || null,
    photoUrl: figma.currentUser.photoUrl || null
  }} : null;
  return {{
    user,
    fileName: figma.root ? figma.root.name : document.title,
    fileKey: figma.fileKey || null,
    editorType: figma.editorType || null,
    url: window.location.href
  }};
}})()"#
    )
}

pub fn file_info_script() -> String {
    format!(
        r#"(async function() {{
  const figma = window.figma;
  if (!figma) return {{ error: {PLUGIN_API_UNAVAILABLE} }};
  const page = figma.currentPage;
  const pages = (figma.root && figma.root.children ? figma.root.children : []).map(function(p) {{
    return {{ id: p.id, name: p.name, isCurrent: page && p.id === page.id }};
  }});
  const sel = (page && page.selection ? page.selection : []).map(function(n) {{
    return {{ id: n.id, name: n.name, type: n.type }};
  }});
  let frames = 0, texts = 0, components = 0, instances = 0;
  if (page && page.children) {{
    const stack = page.children.slice();
    let seen = 0;
    while (stack.length && seen < 5000) {{
      const n = stack.pop();
      seen++;
      if (n.type === 'FRAME') frames++;
      else if (n.type === 'TEXT') texts++;
      else if (n.type === 'COMPONENT' || n.type === 'COMPONENT_SET') components++;
      else if (n.type === 'INSTANCE') instances++;
      if (n.children) {{
        for (let i = 0; i < n.children.length; i++) stack.push(n.children[i]);
      }}
    }}
  }}
  return {{
    fileName: figma.root ? figma.root.name : document.title,
    fileKey: figma.fileKey || null,
    editorType: figma.editorType || 'figma',
    currentPage: page ? {{ id: page.id, name: page.name }} : null,
    pages,
    selectionCount: sel.length,
    selection: sel,
    stats: {{ frames, texts, components, instances }}
  }};
}})()"#
    )
}

pub fn selection_script() -> String {
    format!(
        r#"(async function() {{
  const figma = window.figma;
  if (!figma) return {{ error: {PLUGIN_API_UNAVAILABLE} }};
  const page = figma.currentPage;
  const sel = (page && page.selection ? page.selection : []).map(function(n) {{
    return {{
      id: n.id,
      name: n.name,
      type: n.type,
      x: typeof n.x === 'number' ? Math.round(n.x * 100) / 100 : null,
      y: typeof n.y === 'number' ? Math.round(n.y * 100) / 100 : null,
      width: typeof n.width === 'number' ? Math.round(n.width * 100) / 100 : null,
      height: typeof n.height === 'number' ? Math.round(n.height * 100) / 100 : null
    }};
  }});
  return {{
    page: page ? {{ id: page.id, name: page.name }} : null,
    selection: sel
  }};
}})()"#
    )
}

pub fn metadata_script(node_id: Option<&str>, depth: u32) -> String {
    let target_json = match node_id {
        Some(id) => serde_json::to_string(&normalize_node_id(id)).unwrap_or_else(|_| "null".into()),
        None => "null".to_string(),
    };
    let max_depth = depth.min(20);
    format!(
        r#"(async function() {{
  const figma = window.figma;
  if (!figma) return {{ error: {PLUGIN_API_UNAVAILABLE} }};
  const TARGET_ID = {target_json};
  const MAX_DEPTH = {max_depth};
  const esc = function(s) {{ return String(s == null ? '' : s).replace(/&/g,'&amp;').replace(/"/g,'&quot;').replace(/</g,'&lt;').replace(/>/g,'&gt;'); }};
  const r = function(n) {{ return Math.round(n * 100) / 100; }};
  const getNode = function(id) {{
    return typeof figma.getNodeByIdAsync === 'function' ? figma.getNodeByIdAsync(id) : figma.getNodeById(id);
  }};

  const lines = [];
  const page = figma.currentPage;
  if (page && page.selection && page.selection.length) {{
    lines.push('Currently selected nodes:');
    for (const s of page.selection) {{
      lines.push('  - ' + s.id + ' (' + s.type + '): ' + s.name);
    }}
    lines.push('');
  }}

  if (!TARGET_ID) {{
    lines.push('<document name="' + esc(figma.root ? figma.root.name : '') + '">');
    for (const p of (figma.root && figma.root.children ? figma.root.children : [])) {{
      const cur = page && p.id === page.id ? ' current="true"' : '';
      lines.push('  <page id="' + esc(p.id) + '" name="' + esc(p.name) + '"' + cur + ' />');
    }}
    lines.push('</document>');
    return {{ xml: lines.join('\n') }};
  }}

  const root = await getNode(TARGET_ID);
  if (!root) return {{ error: 'Node not found: ' + TARGET_ID }};

  let count = 0;
  function walk(node, level) {{
    if (count > 2000) return;
    count++;
    const indent = '  '.repeat(level);
    const tag = String(node.type || 'node').toLowerCase().replace(/[^a-z0-9_-]/g, '-');
    let attrs = 'id="' + esc(node.id) + '" name="' + esc(node.name) + '"';
    if (typeof node.x === 'number') attrs += ' x="' + r(node.x) + '"';
    if (typeof node.y === 'number') attrs += ' y="' + r(node.y) + '"';
    if (typeof node.width === 'number') attrs += ' width="' + r(node.width) + '"';
    if (typeof node.height === 'number') attrs += ' height="' + r(node.height) + '"';
    if (node.visible === false) attrs += ' visible="false"';
    const kids = node.children || [];
    if (!kids.length || level >= MAX_DEPTH) {{
      if (kids.length && level >= MAX_DEPTH) attrs += ' children="' + kids.length + '"';
      lines.push(indent + '<' + tag + ' ' + attrs + ' />');
      return;
    }}
    lines.push(indent + '<' + tag + ' ' + attrs + '>');
    for (const child of kids) walk(child, level + 1);
    lines.push(indent + '</' + tag + '>');
  }}
  walk(root, 0);
  return {{ xml: lines.join('\n') }};
}})()"#
    )
}

pub fn design_context_script(node_id: Option<&str>, depth: u32) -> String {
    let target_json = match node_id {
        Some(id) => serde_json::to_string(&normalize_node_id(id)).unwrap_or_else(|_| "null".into()),
        None => "null".to_string(),
    };
    let max_depth = depth.min(20);
    format!(
        r#"(async function() {{
  const figma = window.figma;
  if (!figma) return {{ error: {PLUGIN_API_UNAVAILABLE} }};
  const TARGET_ID = {target_json};
  const MAX_DEPTH = {max_depth};

  const getNode = function(id) {{
    return typeof figma.getNodeByIdAsync === 'function' ? figma.getNodeByIdAsync(id) : figma.getNodeById(id);
  }};
  const getVariable = async function(id) {{
    try {{
      return typeof figma.variables.getVariableByIdAsync === 'function'
        ? await figma.variables.getVariableByIdAsync(id)
        : figma.variables.getVariableById(id);
    }} catch (e) {{ return null; }}
  }};
  const getStyle = async function(id) {{
    try {{
      return typeof figma.getStyleByIdAsync === 'function'
        ? await figma.getStyleByIdAsync(id)
        : figma.getStyleById(id);
    }} catch (e) {{ return null; }}
  }};
  const getMain = async function(inst) {{
    try {{
      return typeof inst.getMainComponentAsync === 'function'
        ? await inst.getMainComponentAsync()
        : inst.mainComponent;
    }} catch (e) {{ return null; }}
  }};

  const esc = function(s) {{ return String(s == null ? '' : s).replace(/&/g,'&amp;').replace(/"/g,'&quot;').replace(/</g,'&lt;').replace(/>/g,'&gt;'); }};
  const escText = function(s) {{ return String(s || '').replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;').replace(/\n/g,'<br/>'); }};
  const r = function(n) {{ return Math.round(n * 100) / 100; }};
  const px = function(n) {{ return r(n) + 'px'; }};
  const hex = function(c, alpha) {{
    const h = function(x) {{ return ('0' + Math.round(Math.max(0, Math.min(1, x)) * 255).toString(16)).slice(-2); }};
    let s = '#' + h(c.r) + h(c.g) + h(c.b);
    const a = (alpha === undefined ? 1 : alpha) * (c.a === undefined ? 1 : c.a);
    if (a < 0.995) s += h(a);
    return s;
  }};

  const vars = {{}}, varOrder = [];
  const textStyles = {{}}, textStyleOrder = [];
  const components = {{}}, componentOrder = [];

  async function varRef(alias, fallback) {{
    if (!alias || !alias.id) return fallback;
    let v = vars[alias.id];
    if (!v) {{
      const variable = await getVariable(alias.id);
      if (!variable) return fallback;
      const web = variable.codeSyntax && variable.codeSyntax.WEB;
      const css = web
        ? String(web).replace(/^var\(\s*/, '').replace(/\s*\)$/, '')
        : '--' + String(variable.name).replace(/[^A-Za-z0-9_-]+/g, '-');
      v = vars[alias.id] = {{ name: variable.name, css, value: fallback, description: variable.description || '' }};
      varOrder.push(alias.id);
    }}
    return 'var(' + v.css + ', ' + fallback + ')';
  }}

  async function paintCss(p) {{
    if (!p || p.visible === false) return null;
    const op = p.opacity === undefined ? 1 : p.opacity;
    if (p.type === 'SOLID') return varRef(p.boundVariables && p.boundVariables.color, hex(p.color, op));
    if (String(p.type).indexOf('GRADIENT') === 0) {{
      const stops = (p.gradientStops || []).map(function(s) {{ return hex(s.color, op) + ' ' + Math.round(s.position * 100) + '%'; }}).join(', ');
      const kind = p.type === 'GRADIENT_RADIAL' ? 'radial-gradient' : p.type === 'GRADIENT_ANGULAR' ? 'conic-gradient' : 'linear-gradient';
      return kind + '(' + stops + ')';
    }}
    if (p.type === 'IMAGE') return 'image(' + String(p.scaleMode || 'FILL').toLowerCase() + ')';
    return String(p.type).toLowerCase();
  }}

  async function paintsCss(paints) {{
    if (!Array.isArray(paints)) return null;
    const out = [];
    for (const p of paints) {{ const c = await paintCss(p); if (c) out.push(c); }}
    return out.length ? out.reverse().join(', ') : null;
  }}

  let roots = [];
  if (TARGET_ID) {{
    const n = await getNode(TARGET_ID);
    if (!n) return {{ error: 'Node not found: ' + TARGET_ID }};
    roots = [n];
  }} else {{
    const sel = figma.currentPage && figma.currentPage.selection ? figma.currentPage.selection : [];
    if (!sel.length) return {{ error: 'No node selected and no nodeId provided.' }};
    roots = sel;
  }}

  let nodeCount = 0;
  const lines = [];

  async function renderNode(node, level) {{
    if (node.visible === false) return;
    if (nodeCount > 1500) return;
    nodeCount++;
    const indent = '  '.repeat(level);
    const styles = [];
    if (typeof node.width === 'number') styles.push('width:' + px(node.width));
    if (typeof node.height === 'number') styles.push('height:' + px(node.height));
    if (node.layoutMode && node.layoutMode !== 'NONE') {{
      styles.push('display:flex');
      styles.push('flex-direction:' + (node.layoutMode === 'HORIZONTAL' ? 'row' : 'column'));
      if (node.itemSpacing) styles.push('gap:' + px(node.itemSpacing));
      if (node.paddingTop || node.paddingRight || node.paddingBottom || node.paddingLeft) {{
        styles.push('padding:' + px(node.paddingTop || 0) + ' ' + px(node.paddingRight || 0) + ' ' + px(node.paddingBottom || 0) + ' ' + px(node.paddingLeft || 0));
      }}
    }}
    if (typeof node.opacity === 'number' && node.opacity < 0.995) styles.push('opacity:' + r(node.opacity));
    if (typeof node.cornerRadius === 'number' && node.cornerRadius > 0) styles.push('border-radius:' + px(node.cornerRadius));

    const bg = await paintsCss(node.fills);
    if (bg) styles.push((node.type === 'TEXT' ? 'color:' : 'background:') + bg);
    const stroke = await paintsCss(node.strokes);
    if (stroke && typeof node.strokeWeight === 'number' && node.strokeWeight > 0) {{
      styles.push('border:' + px(node.strokeWeight) + ' solid ' + stroke);
    }}

    let extraAttrs = '';
    if (node.type === 'INSTANCE') {{
      const main = await getMain(node);
      if (main) {{
        if (!components[main.id]) {{
          components[main.id] = {{ name: main.name, description: main.description || '' }};
          componentOrder.push(main.id);
        }}
        extraAttrs += ' component="' + esc(main.name) + '"';
      }}
    }}

    if (node.type === 'TEXT') {{
      if (node.fontName && typeof node.fontName === 'object') {{
        styles.push('font-family:"' + node.fontName.family + '"');
        if (node.fontName.style) styles.push('font-style-name:"' + node.fontName.style + '"');
      }}
      if (typeof node.fontSize === 'number') styles.push('font-size:' + px(node.fontSize));
      if (typeof node.textStyleId === 'string' && node.textStyleId) {{
        if (!textStyles[node.textStyleId]) {{
          const st = await getStyle(node.textStyleId);
          if (st) {{
            textStyles[node.textStyleId] = {{ name: st.name, description: st.description || '' }};
            textStyleOrder.push(node.textStyleId);
          }}
        }}
        if (textStyles[node.textStyleId]) extraAttrs += ' text-style="' + esc(textStyles[node.textStyleId].name) + '"';
      }}
    }}

    const tag = node.type === 'TEXT' ? 'text' : (node.type === 'VECTOR' || node.type === 'BOOLEAN_OPERATION') ? 'svg' : 'div';
    const attrs = 'data-node-id="' + esc(node.id) + '" data-name="' + esc(node.name) + '"' + extraAttrs + (styles.length ? ' style="' + esc(styles.join(';')) + '"' : '');

    if (node.type === 'TEXT') {{
      lines.push(indent + '<text ' + attrs + '>' + escText(node.characters) + '</text>');
      return;
    }}
    const kids = node.children || [];
    if (!kids.length || level >= MAX_DEPTH || tag === 'svg') {{
      const cutNote = kids.length && level >= MAX_DEPTH ? ' data-truncated-children="' + kids.length + '"' : '';
      lines.push(indent + '<' + tag + ' ' + attrs + cutNote + ' />');
      return;
    }}
    lines.push(indent + '<' + tag + ' ' + attrs + '>');
    for (const child of kids) await renderNode(child, level + 1);
    lines.push(indent + '</' + tag + '>');
  }}

  for (const rt of roots) await renderNode(rt, 0);

  if (varOrder.length) {{
    lines.push('\n/* Variables */');
    for (const id of varOrder) {{
      const v = vars[id];
      lines.push('  ' + v.css + ': ' + v.value + '; /* ' + v.name + (v.description ? ' — ' + v.description : '') + ' */');
    }}
  }}
  if (textStyleOrder.length) {{
    lines.push('\n/* Text Styles */');
    for (const id of textStyleOrder) {{
      const s = textStyles[id];
      lines.push('  ' + s.name + (s.description ? ': ' + s.description : ''));
    }}
  }}
  if (componentOrder.length) {{
    lines.push('\n/* Components */');
    for (const id of componentOrder) {{
      const c = components[id];
      lines.push('  ' + c.name + (c.description ? ': ' + c.description : ''));
    }}
  }}

  return {{ markup: lines.join('\n'), nodeCount }};
}})()"#
    )
}

pub fn screenshot_script(node_id: Option<&str>, scale: f64) -> String {
    let target_json = match node_id {
        Some(id) => serde_json::to_string(&normalize_node_id(id)).unwrap_or_else(|_| "null".into()),
        None => "null".to_string(),
    };
    let clamped_scale = scale.clamp(0.5, 3.0);
    format!(
        r#"(async function() {{
  const figma = window.figma;
  if (!figma) return {{ error: {PLUGIN_API_UNAVAILABLE} }};
  const TARGET_ID = {target_json};
  const getNode = function(id) {{
    return typeof figma.getNodeByIdAsync === 'function' ? figma.getNodeByIdAsync(id) : figma.getNodeById(id);
  }};
  let node = null;
  if (TARGET_ID) {{
    node = await getNode(TARGET_ID);
  }} else {{
    const sel = figma.currentPage && figma.currentPage.selection ? figma.currentPage.selection : [];
    node = sel[0] || figma.currentPage;
  }}
  if (!node) return {{ error: 'No target node found for screenshot.' }};
  if (typeof node.exportAsync !== 'function') return {{ error: 'Node does not support exportAsync: ' + node.type }};
  const bytes = await node.exportAsync({{ format: 'PNG', constraint: {{ type: 'SCALE', value: {clamped_scale} }} }});
  let binary = '';
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {{
    binary += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));
  }}
  return {{
    nodeId: node.id,
    name: node.name,
    width: typeof node.width === 'number' ? Math.round(node.width) : null,
    height: typeof node.height === 'number' ? Math.round(node.height) : null,
    base64: btoa(binary)
  }};
}})()"#
    )
}

pub fn variable_defs_script(node_id: Option<&str>) -> String {
    let target_json = match node_id {
        Some(id) => serde_json::to_string(&normalize_node_id(id)).unwrap_or_else(|_| "null".into()),
        None => "null".to_string(),
    };
    format!(
        r#"(async function() {{
  const figma = window.figma;
  if (!figma || !figma.variables) return {{ error: {PLUGIN_API_UNAVAILABLE} }};
  const TARGET_ID = {target_json};
  const cols = typeof figma.variables.getLocalVariableCollectionsAsync === 'function'
    ? await figma.variables.getLocalVariableCollectionsAsync()
    : figma.variables.getLocalVariableCollections();
  const vars = typeof figma.variables.getLocalVariablesAsync === 'function'
    ? await figma.variables.getLocalVariablesAsync()
    : figma.variables.getLocalVariables();

  const colMap = {{}};
  for (const c of (cols || [])) {{
    colMap[c.id] = {{
      id: c.id,
      name: c.name,
      defaultModeId: c.defaultModeId,
      modes: c.modes || []
    }};
  }}

  let filterIds = null;
  if (TARGET_ID) {{
    const getNode = function(id) {{
      return typeof figma.getNodeByIdAsync === 'function' ? figma.getNodeByIdAsync(id) : figma.getNodeById(id);
    }};
    const node = await getNode(TARGET_ID);
    if (!node) return {{ error: 'Node not found: ' + TARGET_ID }};
    filterIds = new Set();
    const collect = function(obj) {{
      if (!obj || typeof obj !== 'object') return;
      if (obj.type === 'VARIABLE_ALIAS' && obj.id) filterIds.add(obj.id);
      for (const k of Object.keys(obj)) collect(obj[k]);
    }};
    collect(node.boundVariables);
  }}

  const out = [];
  for (const v of (vars || [])) {{
    if (filterIds && !filterIds.has(v.id)) continue;
    out.push({{
      id: v.id,
      name: v.name,
      collection: colMap[v.variableCollectionId] ? colMap[v.variableCollectionId].name : v.variableCollectionId,
      resolvedType: v.resolvedType,
      description: v.description || '',
      codeSyntax: v.codeSyntax || {{}},
      valuesByMode: v.valuesByMode || {{}}
    }});
  }}
  return {{ collections: Object.values(colMap), variables: out }};
}})()"#
    )
}

pub fn styles_script() -> String {
    format!(
        r#"(async function() {{
  const figma = window.figma;
  if (!figma) return {{ error: {PLUGIN_API_UNAVAILABLE} }};
  const paintStyles = typeof figma.getLocalPaintStylesAsync === 'function'
    ? await figma.getLocalPaintStylesAsync()
    : (figma.getLocalPaintStyles ? figma.getLocalPaintStyles() : []);
  const textStyles = typeof figma.getLocalTextStylesAsync === 'function'
    ? await figma.getLocalTextStylesAsync()
    : (figma.getLocalTextStyles ? figma.getLocalTextStyles() : []);
  const effectStyles = typeof figma.getLocalEffectStylesAsync === 'function'
    ? await figma.getLocalEffectStylesAsync()
    : (figma.getLocalEffectStyles ? figma.getLocalEffectStyles() : []);
  return {{
    paintStyles: paintStyles.map(s => ({{ id: s.id, name: s.name, description: s.description || '', paints: s.paints }})),
    textStyles: textStyles.map(s => ({{ id: s.id, name: s.name, description: s.description || '', fontName: s.fontName, fontSize: s.fontSize, lineHeight: s.lineHeight, letterSpacing: s.letterSpacing }})),
    effectStyles: effectStyles.map(s => ({{ id: s.id, name: s.name, description: s.description || '', effects: s.effects }}))
  }};
}})()"#
    )
}

pub fn download_assets_script(node_ids: &[String], format: &str, scale: f64) -> String {
    let normalized: Vec<String> = node_ids.iter().map(|s| normalize_node_id(s)).collect();
    let ids_json = serde_json::to_string(&normalized).unwrap_or_else(|_| "[]".into());
    let fmt = if format.eq_ignore_ascii_case("PNG") {
        "PNG"
    } else {
        "SVG"
    };
    let clamped_scale = scale.clamp(0.5, 4.0);
    format!(
        r#"(async function() {{
  const figma = window.figma;
  if (!figma) return {{ error: {PLUGIN_API_UNAVAILABLE} }};
  const IDS = {ids_json};
  const FMT = "{fmt}";
  const getNode = function(id) {{
    return typeof figma.getNodeByIdAsync === 'function' ? figma.getNodeByIdAsync(id) : figma.getNodeById(id);
  }};
  const results = [];
  for (const id of IDS) {{
    const node = await getNode(id);
    if (!node || typeof node.exportAsync !== 'function') {{
      results.push({{ nodeId: id, error: 'Node not found or not exportable' }});
      continue;
    }}
    const opts = FMT === 'PNG'
      ? {{ format: 'PNG', constraint: {{ type: 'SCALE', value: {clamped_scale} }} }}
      : {{ format: 'SVG' }};
    const bytes = await node.exportAsync(opts);
    let binary = '';
    const chunk = 0x8000;
    for (let i = 0; i < bytes.length; i += chunk) {{
      binary += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));
    }}
    results.push({{
      nodeId: node.id,
      name: node.name,
      format: FMT,
      width: typeof node.width === 'number' ? Math.round(node.width) : null,
      height: typeof node.height === 'number' ? Math.round(node.height) : null,
      base64: btoa(binary)
    }});
  }}
  return {{ assets: results }};
}})()"#
    )
}

pub fn use_figma_script(code: &str) -> String {
    format!(
        r#"(async function() {{
  const figma = window.figma;
  if (!figma) return {{ error: {PLUGIN_API_UNAVAILABLE} }};

  const NS = "finnos_mcp", KEY = "txn";
  const token = "t" + Date.now().toString(36) + Math.random().toString(36).slice(2);
  let previous = "";
  let marked = false;
  try {{
    previous = figma.root.getSharedPluginData(NS, KEY);
    figma.commitUndo();
    figma.root.setSharedPluginData(NS, KEY, token);
    marked = true;
  }} catch (e) {{}}

  const settle = function() {{ return new Promise(function(r) {{ setTimeout(r, 0); }}); }};

  const api = new Proxy(figma, {{
    get(target, prop, receiver) {{
      if (prop === 'createAutoLayout') {{
        return function(direction) {{
          const f = target.createFrame();
          f.layoutMode = direction === 'HORIZONTAL' ? 'HORIZONTAL' : 'VERTICAL';
          f.primaryAxisSizingMode = 'AUTO';
          f.counterAxisSizingMode = 'AUTO';
          return f;
        }};
      }}
      const val = Reflect.get(target, prop, receiver);
      return typeof val === 'function' ? val.bind(target) : val;
    }}
  }});

  let value;
  try {{
    value = await (async function(figma) {{
{code}
    }}).call(undefined, api);
  }} catch (err) {{
    const message = (err && err.message) ? err.message : String(err);
    if (!marked) {{
      return {{ error: message, rolledBack: false }};
    }}
    let rolledBack = false;
    try {{
      figma.commitUndo();
      figma.triggerUndo();
      await settle();
      rolledBack = figma.root.getSharedPluginData(NS, KEY) === previous;
    }} catch (e) {{}}
    return {{ error: message, rolledBack }};
  }}

  try {{
    if (marked) figma.root.setSharedPluginData(NS, KEY, previous);
    figma.commitUndo();
  }} catch (e) {{}}

  const seen = new WeakSet();
  const serialized = JSON.stringify(value === undefined ? null : value, function(_k, v) {{
    if (typeof v === 'function' || typeof v === 'symbol') return undefined;
    if (typeof v === 'bigint') return v.toString();
    if (v && typeof v === 'object') {{
      if (typeof v.id === 'string' && typeof v.type === 'string' && 'removed' in v && 'parent' in v) {{
        return {{ id: v.id, name: v.name, type: v.type }};
      }}
      if (ArrayBuffer.isView(v)) return '<' + v.constructor.name + ' ' + v.length + '>';
      if (seen.has(v)) return '[Circular]';
      seen.add(v);
    }}
    return v;
  }});

  const MAX = 200000;
  if (serialized && serialized.length > MAX) {{
    return {{ result: serialized.slice(0, MAX), truncated: true, length: serialized.length }};
  }}
  return {{ result: serialized }};
}})()"#
    )
}
