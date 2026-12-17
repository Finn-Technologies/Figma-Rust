declare namespace figmaOhos {
  export function startServices(
    mcpPort: number,
    fontPort: number,
    writeTools: boolean,
    onEvalJs: (err: Error | null, args: [number, string]) => void,
  ): void;

  export function getDesktopFontsJson(): string;
  export function getFontFileBase64(path: string): string | null;
  export function refreshFonts(): number;
  export function getFontCount(): number;
  export function setActiveTab(tabId: string, title: string, url: string): void;
  export function resolveMcpEval(callId: number, ok: boolean, payload: string): void;
  export function setMcpWriteTools(enabled: boolean): void;
  export function normalizeFigmaUrl(raw: string): string | null;
}

export default figmaOhos;
