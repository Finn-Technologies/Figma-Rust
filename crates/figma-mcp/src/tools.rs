use serde_json::{json, Value};

pub fn tool_definitions(write_tools_enabled: bool) -> Vec<Value> {
    let mut tools = vec![
        json!({
            "name": "get_design_context",
            "description": "Get the design context for a layer or your current selection in Figma: compact markup with CSS (flex layout, sizes, colors, borders, radii, shadows, fonts), bound variables as var(--name, value), text style names, component/variant names, and legends. When nodeId is omitted, uses the current selection.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "nodeId": {
                        "type": "string",
                        "description": "Node ID in '1:2' or '1-2' format. Omit to use current selection."
                    },
                    "depth": {
                        "type": "number",
                        "description": "Maximum tree depth to traverse (default: 10)."
                    },
                    "clientFrameworks": {
                        "type": "string",
                        "description": "Optional comma-separated frameworks (accepted for compatibility with Figma remote MCP)."
                    },
                    "clientLanguages": {
                        "type": "string",
                        "description": "Optional comma-separated languages (accepted for compatibility with Figma remote MCP)."
                    }
                }
            }
        }),
        json!({
            "name": "get_metadata",
            "description": "Sparse XML outline of the document — layer IDs, types, names, positions and sizes only. Without nodeId lists all pages; pass a page or node ID to outline that subtree.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "nodeId": {
                        "type": "string",
                        "description": "Page or node ID ('1:2' or '1-2'). Omit to list pages."
                    },
                    "depth": {
                        "type": "number",
                        "description": "Maximum depth to traverse (default: 8)."
                    }
                }
            }
        }),
        json!({
            "name": "get_file_info",
            "description": "Returns JSON metadata about the current Figma file: file name, current page, page list, selection summary, and page-level statistics.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }),
        json!({
            "name": "get_selection",
            "description": "Returns the currently selected nodes (ID, name, type, bounds) in the active Figma tab.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }),
        json!({
            "name": "get_screenshot",
            "description": "Capture a PNG screenshot of a Figma node (or the current selection) directly from the Figma canvas via exportAsync.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "nodeId": {
                        "type": "string",
                        "description": "Node ID ('1:2' or '1-2'). Omit to capture the current selection."
                    },
                    "scale": {
                        "type": "number",
                        "description": "Export scale factor (0.5 to 3, default: 2)."
                    }
                }
            }
        }),
        json!({
            "name": "get_variable_defs",
            "description": "Returns local Figma variables and collections (names, types, mode values, codeSyntax, descriptions), or variables bound to a specific node.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "nodeId": {
                        "type": "string",
                        "description": "Optional node ID to inspect bound variables; omit to list all local variables."
                    }
                }
            }
        }),
        json!({
            "name": "get_styles",
            "description": "Returns all local paint, text, effect, and grid styles defined in the current Figma file.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }),
        json!({
            "name": "download_assets",
            "description": "Exports one or more Figma nodes as SVG or PNG via exportAsync and serves them from the local MCP asset URL (http://127.0.0.1:3845/assets/:id).",
            "inputSchema": {
                "type": "object",
                "required": ["nodeIds"],
                "properties": {
                    "nodeIds": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "List of node IDs ('1:2' or '1-2') to export."
                    },
                    "format": {
                        "type": "string",
                        "enum": ["SVG", "PNG"],
                        "description": "Export format (default: SVG)."
                    },
                    "scale": {
                        "type": "number",
                        "description": "PNG scale factor (default: 2)."
                    }
                }
            }
        }),
        json!({
            "name": "whoami",
            "description": "Returns the currently signed-in Figma user, active file name, and tab URL.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }),
        json!({
            "name": "get_code_connect_map",
            "description": "Returns registered Code Connect mappings between Figma node IDs and codebase components.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "nodeId": {
                        "type": "string",
                        "description": "Optional node ID to filter mappings."
                    }
                }
            }
        }),
        json!({
            "name": "add_code_connect_map",
            "description": "Register a Code Connect mapping between a Figma node ID and a source component.",
            "inputSchema": {
                "type": "object",
                "required": ["nodeId", "componentName", "source"],
                "properties": {
                    "nodeId": { "type": "string" },
                    "componentName": { "type": "string" },
                    "source": { "type": "string" }
                }
            }
        }),
    ];

    if write_tools_enabled {
        tools.push(json!({
            "name": "use_figma",
            "description": "Execute async JavaScript against the live Figma Plugin API (`figma`) in the active tab with atomic undo rollback on error. Top-level `await` and `return` are supported.",
            "inputSchema": {
                "type": "object",
                "required": ["code"],
                "properties": {
                    "code": {
                        "type": "string",
                        "description": "Async function body with `figma` in scope. Return any JSON-serializable result."
                    },
                    "description": {
                        "type": "string",
                        "description": "Short human-readable description of what the script does."
                    }
                }
            }
        }));
    }

    tools
}
