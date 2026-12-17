import { webview } from '@kit.ArkWeb';
import { common } from '@kit.AbilityKit';
import { window } from '@kit.ArkUI';
import { pasteboard } from '@kit.BasicServicesKit';
import { KeyCode } from '@kit.InputKit';
import figmaOhos from 'libfigma_ohos.so';

const FIGMA_HOME_URL = 'https://www.figma.com/files/recents-and-sharing';
const WIN_USER_AGENT =
  'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36';
const MCP_PORT = 3845;
const FONT_PORT = 44950;

interface FigmaTabModel {
  id: string;
  title: string;
  url: string;
  isHome: boolean;
  controller: webview.WebviewController;
}

function isFigmaFileUrl(url: string): boolean {
  return (
    url.includes('figma.com/design/') ||
    url.includes('figma.com/file/') ||
    url.includes('figma.com/board/') ||
    url.includes('figma.com/slides/') ||
    url.includes('figma.com/deck/') ||
    url.includes('figma.com/proto/')
  );
}

function isAuthRedeemUrl(url: string): boolean {
  return url.includes('/app_auth/redeem') || url.includes('app_auth/redeem');
}

function buildDesktopInitScript(isHome: boolean): string {
  return `(function() {
    if (window.__finnosInit) return;
    window.__finnosInit = true;
    const IS_HOME = ${isHome ? 'true' : 'false'};
    const host = window.__finnosOhos;
    if (!host) return;

    function isFilePath(u) {
      try {
        const parsed = new URL(u, location.origin);
        return parsed.hostname.endsWith('figma.com') &&
          /^\\/(design|file|board|slides|deck|proto)\\//.test(parsed.pathname);
      } catch (e) { return false; }
    }

    if (!window.__figmaDesktop) {
      window.__figmaContent = false;
      window.__figmaDesktop = {
        version: 111,
        appVersion: '999.0.0',
        fileBrowser: IS_HOME,
        postMessage: function(name, args) {
          if (name === 'startAppAuth' && args && typeof args.grantPath === 'string') {
            host.startAppAuth(args.grantPath);
          } else if (name === 'finishAppAuth') {
            host.finishAppAuth((args && args.redirectURL) || '');
          } else if (name === 'openFile' && args) {
            let url = args.url || '';
            if (!url && args.fileKey) {
              const kind = args.editorType === 'whiteboard' ? 'board' : args.editorType === 'slides' ? 'slides' : 'design';
              url = 'https://www.figma.com/' + kind + '/' + args.fileKey + '/' + encodeURIComponent(args.title || 'Untitled');
            }
            if (url) host.openFileTab(url);
          } else if ((name === 'openTab' || name === 'newTab' || name === 'openPrototype') && args) {
            const u = typeof args === 'string' ? args : (args.url || args.path || '');
            if (u) host.openFileTab(u.startsWith('/') ? 'https://www.figma.com' + u : u);
          } else if ((name === 'openExternal' || name === 'openUrl') && args) {
            const u = typeof args === 'string' ? args : (args.url || '');
            if (u) host.openExternal(u);
          }
        },
        registerCallback: function() { return function() {}; },
        promiseMessage: function(name, args) {
          if (name === 'isSystemDarkMode') return Promise.resolve(true);
          if (name === 'getFonts' || name === 'getModifiedFonts' || name === 'getFontsModifiedAt') {
            try {
              return Promise.resolve(JSON.parse(host.getDesktopFontsJson()));
            } catch (e) {
              return Promise.resolve({});
            }
          }
          if (name === 'getFontFile') {
            const p = args && typeof args.path === 'string' ? args.path : '';
            if (!p) return Promise.resolve(null);
            const b64 = host.getFontFileBase64(p);
            if (!b64) return Promise.resolve(null);
            try {
              const bin = atob(b64);
              const bytes = new Uint8Array(bin.length);
              for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
              return Promise.resolve(bytes.buffer);
            } catch (e) {
              return Promise.resolve(null);
            }
          }
          return Promise.resolve(null);
        },
        setMessageHandler: function() {}
      };
    }

    if (IS_HOME) {
      document.addEventListener('click', function(e) {
        const a = e.target && e.target.closest ? e.target.closest('a[href]') : null;
        if (a && isFilePath(a.href)) {
          e.preventDefault();
          e.stopPropagation();
          host.openFileTab(a.href);
        }
      }, true);

      const origPushState = history.pushState.bind(history);
      history.pushState = function(state, title, url) {
        if (typeof url === 'string' && isFilePath(url)) {
          host.openFileTab(new URL(url, location.origin).href);
          return;
        }
        return origPushState(state, title, url);
      };
    }

    window.__finnosMcpEval = async function(callId, asyncFn) {
      try {
        const data = await asyncFn();
        host.resolveMcpEval(callId, true, JSON.stringify(data === undefined ? null : data));
      } catch (err) {
        host.resolveMcpEval(callId, false, (err && err.message) ? err.message : String(err));
      }
    };

    // Route 2-finger pinch gestures to Figma's canvas instead of zooming the full page
    let lastX = window.innerWidth / 2;
    let lastY = window.innerHeight / 2;
    window.addEventListener('pointermove', (e) => { lastX = e.clientX; lastY = e.clientY; }, { passive: true, capture: true });
    let lastScale = 1;
    window.addEventListener('gesturestart', (e) => { e.preventDefault(); lastScale = e.scale || 1; }, { passive: false, capture: true });
    window.addEventListener('gesturechange', (e) => {
      e.preventDefault();
      const s = e.scale || 1;
      const ratio = s / (lastScale || 1);
      lastScale = s;
      if (Math.abs(ratio - 1) < 0.0005) return;
      const t = document.elementFromPoint(lastX, lastY) || document.querySelector('canvas') || document.body;
      if (t) {
        t.dispatchEvent(new WheelEvent('wheel', {
          bubbles: true, cancelable: true, ctrlKey: true,
          clientX: lastX, clientY: lastY, deltaY: -Math.log(ratio) * 180, deltaMode: 0
        }));
      }
    }, { passive: false, capture: true });
    window.addEventListener('gestureend', (e) => { e.preventDefault(); lastScale = 1; }, { passive: false, capture: true });
  })();`;
}

class ArkWebHostBridge {
  private onOpenFile: (url: string) => void;
  private onOpenExternal: (url: string) => void;
  private onFinishAuth: (redirectUrl: string) => void;

  constructor(
    onOpenFile: (url: string) => void,
    onOpenExternal: (url: string) => void,
    onFinishAuth: (redirectUrl: string) => void,
  ) {
    this.onOpenFile = onOpenFile;
    this.onOpenExternal = onOpenExternal;
    this.onFinishAuth = onFinishAuth;
  }

  getDesktopFontsJson(): string {
    return figmaOhos.getDesktopFontsJson();
  }

  getFontFileBase64(path: string): string {
    return figmaOhos.getFontFileBase64(path) ?? '';
  }

  openFileTab(url: string): void {
    this.onOpenFile(url);
  }

  openExternal(url: string): void {
    this.onOpenExternal(url);
  }

  startAppAuth(grantPath: string): void {
    if (grantPath.startsWith('/')) {
      this.onOpenExternal(`https://www.figma.com${grantPath}?desktop_protocol=figma`);
    }
  }

  finishAppAuth(redirectUrl: string): void {
    this.onFinishAuth(redirectUrl);
  }

  resolveMcpEval(callId: number, ok: boolean, payload: string): void {
    figmaOhos.resolveMcpEval(callId, ok, payload);
  }
}

@Entry
@Component
struct Index {
  @State tabs: FigmaTabModel[] = [];
  @State activeIndex: number = 0;
  @State hoveredTab: number = -1;
  @State closeHovered: boolean = false;
  @State mcpWriteTools: boolean = true;
  @State allowDuplicateTabs: boolean = false;
  @State fontCount: number = 0;
  @StorageLink('isMaximized') isMaximized: boolean = false;
  @StorageLink('pendingDeepLink') @Watch('onDeepLinkChanged') pendingDeepLink: string = '';

  private nextTabId: number = 1;
  private hostBridge: ArkWebHostBridge | null = null;

  aboutToAppear(): void {
    webview.WebviewController.initializeWebEngine();

    this.hostBridge = new ArkWebHostBridge(
      (url: string) => this.openUrlInTab(url),
      (url: string) => this.openInDefaultBrowser(url),
      (redirectUrl: string) => this.completeAuthRedirect(redirectUrl),
    );

    // Tab 0 is always the pinned Home / File Browser tab
    this.tabs = [{
      id: 'tab-home',
      title: 'Home',
      url: FIGMA_HOME_URL,
      isHome: true,
      controller: new webview.WebviewController(),
    }];

    // Start Rust local font server (:44950) + MCP server (:3845)
    figmaOhos.startServices(
      MCP_PORT,
      FONT_PORT,
      this.mcpWriteTools,
      (_err, args) => {
        const callId = args[0];
        const script = args[1];
        this.runMcpScriptInActiveTab(callId, script);
      },
    );

    this.fontCount = figmaOhos.getFontCount();
    this.syncActiveTabToRust();
    if (this.pendingDeepLink) {
      this.onDeepLinkChanged();
    }
  }

  onDeepLinkChanged(): void {
    const url = this.pendingDeepLink;
    if (!url) {
      return;
    }
    this.pendingDeepLink = '';
    this.openUrlInTab(url);
  }

  private openInDefaultBrowser(url: string): void {
    const ctx = AppStorage.get<common.UIAbilityContext>('abilityContext');
    if (ctx) {
      ctx.openLink(url, { appLinkingOnly: false }).catch(() => {});
    }
  }

  private completeAuthRedirect(redirectUrl: string): void {
    if (!redirectUrl || !redirectUrl.startsWith('/')) {
      return;
    }
    const full = `https://www.figma.com${redirectUrl}`;
    const active = this.tabs[this.activeIndex];
    if (active) {
      active.url = full;
      active.controller.loadUrl(full);
    }
  }

  private openUrlInTab(url: string): void {
    if (isAuthRedeemUrl(url)) {
      const active = this.tabs[this.activeIndex];
      if (active) {
        active.url = url;
        active.controller.loadUrl(url);
      }
      return;
    }

    if (!this.allowDuplicateTabs) {
      const existing = this.tabs.findIndex((t, i) => i > 0 && t.url === url);
      if (existing >= 0) {
        this.activeIndex = existing;
        this.syncActiveTabToRust();
        return;
      }
    }

    const id = `tab-${this.nextTabId++}`;
    this.tabs = [
      ...this.tabs,
      {
        id,
        title: 'Loading…',
        url,
        isHome: false,
        controller: new webview.WebviewController(),
      },
    ];
    this.activeIndex = this.tabs.length - 1;
    this.syncActiveTabToRust();
  }

  private closeTab(index: number): void {
    if (index <= 0 || index >= this.tabs.length) {
      return;
    }
    this.tabs = this.tabs.filter((_, i) => i !== index);
    if (this.activeIndex >= this.tabs.length) {
      this.activeIndex = this.tabs.length - 1;
    }
    this.syncActiveTabToRust();
  }

  private syncActiveTabToRust(): void {
    const active = this.tabs[this.activeIndex];
    if (active) {
      figmaOhos.setActiveTab(active.id, active.title, active.url);
    }
  }

  private runMcpScriptInActiveTab(callId: number, script: string): void {
    const active = this.tabs[this.activeIndex];
    if (!active) {
      figmaOhos.resolveMcpEval(callId, false, 'No active Figma tab');
      return;
    }
    const wrapped = `if (window.__finnosMcpEval) { window.__finnosMcpEval(${callId}, async function() { return await (${script}); }); } else if (window.__finnosOhos) { window.__finnosOhos.resolveMcpEval(${callId}, false, 'Tab bridge not initialized yet'); }`;
    active.controller.runJavaScript(wrapped).catch((err: Error) => {
      figmaOhos.resolveMcpEval(callId, false, err.message);
    });
  }

  private copyMcpUrl(): void {
    const data = pasteboard.createData(pasteboard.MIMETYPE_TEXT_PLAIN, `http://127.0.0.1:${MCP_PORT}/mcp`);
    pasteboard.getSystemPasteboard().setData(data).catch(() => {});
  }

  private startWindowDrag(): void {
    const win = AppStorage.get<window.Window>('mainWindow');
    if (win) {
      win.startMoving().catch(() => {});
    }
  }

  private minimizeWindow(): void {
    const win = AppStorage.get<window.Window>('mainWindow');
    if (win) {
      win.minimize().catch(() => {});
    }
  }

  private toggleMaximizeWindow(): void {
    const win = AppStorage.get<window.Window>('mainWindow');
    if (!win) {
      return;
    }
    if (this.isMaximized) {
      win.recover().catch(() => {});
    } else {
      win.maximize().catch(() => {});
    }
  }

  private closeWindow(): void {
    const ctx = AppStorage.get<common.UIAbilityContext>('abilityContext');
    if (ctx) {
      ctx.terminateSelf().catch(() => {});
    }
  }

  private handlePcShortcut(event: KeyEvent): void {
    if (event.type !== KeyType.Down) {
      return;
    }
    const ctrl = event.getModifierKeyState ? event.getModifierKeyState(['Ctrl']) : false;
    if (!ctrl) {
      return;
    }
    const shift = event.getModifierKeyState ? event.getModifierKeyState(['Shift']) : false;
    if (event.keyCode === KeyCode.KEYCODE_T) {
      this.openUrlInTab(FIGMA_HOME_URL);
    } else if (event.keyCode === KeyCode.KEYCODE_W) {
      this.closeTab(this.activeIndex);
    } else if (event.keyCode === KeyCode.KEYCODE_R) {
      const active = this.tabs[this.activeIndex];
      if (active) active.controller.refresh();
    } else if (event.keyCode === KeyCode.KEYCODE_TAB && this.tabs.length > 1) {
      this.activeIndex = shift
        ? (this.activeIndex === 0 ? this.tabs.length - 1 : this.activeIndex - 1)
        : (this.activeIndex + 1) % this.tabs.length;
      this.syncActiveTabToRust();
    } else if (event.keyCode >= KeyCode.KEYCODE_1 && event.keyCode <= KeyCode.KEYCODE_9) {
      const idx = event.keyCode - KeyCode.KEYCODE_1;
      if (idx < this.tabs.length) {
        this.activeIndex = idx;
        this.syncActiveTabToRust();
      }
    }
  }

  @Builder
  OverflowMenu() {
    Menu() {
      MenuItem({ content: 'Back' }).onClick(() => {
        const active = this.tabs[this.activeIndex];
        if (active && active.controller.accessBackward()) active.controller.backward();
      })
      MenuItem({ content: 'Forward' }).onClick(() => {
        const active = this.tabs[this.activeIndex];
        if (active && active.controller.accessForward()) active.controller.forward();
      })
      MenuItem({ content: 'Reload Tab (Ctrl+R)' }).onClick(() => {
        const active = this.tabs[this.activeIndex];
        if (active) active.controller.refresh();
      })
      MenuItem({ content: `Copy MCP URL (:${MCP_PORT}/mcp)` }).onClick(() => {
        this.copyMcpUrl();
      })
      MenuItem({
        content: this.mcpWriteTools ? '✓ MCP Write Tools (use_figma)' : 'MCP Write Tools (use_figma)',
      }).onClick(() => {
        this.mcpWriteTools = !this.mcpWriteTools;
        figmaOhos.setMcpWriteTools(this.mcpWriteTools);
      })
      MenuItem({ content: `Rescan Local Fonts (${this.fontCount})` }).onClick(() => {
        this.fontCount = figmaOhos.refreshFonts();
      })
      MenuItem({
        content: this.allowDuplicateTabs ? '✓ Allow Duplicate Tabs' : 'Allow Duplicate Tabs',
      }).onClick(() => {
        this.allowDuplicateTabs = !this.allowDuplicateTabs;
      })
    }
  }

  build() {
    Column() {
      // OpenHarmony PC (2in1) integrated 38vp official Figma-style top bar
      Row() {
        // Pinned Home tab
        Button('⌂')
          .type(ButtonType.Normal)
          .width(40)
          .height(38)
          .fontSize(15)
          .fontColor(this.activeIndex === 0 ? '#FFFFFF' : '#B3B3B3')
          .backgroundColor(this.activeIndex === 0 ? '#2C2C2C' : '#1E1E1E')
          .border({ width: { right: 1 }, color: '#2C2C2C' })
          .onClick(() => {
            this.activeIndex = 0;
            this.syncActiveTabToRust();
          })

        // File tabs (1..N) + new tab button
        Row() {
          ForEach(this.tabs, (tab: FigmaTabModel, idx: number) => {
            if (idx > 0) {
              Row() {
                Text(tab.title)
                  .fontSize(12)
                  .fontColor(this.activeIndex === idx ? '#FFFFFF' : '#9E9E9E')
                  .maxLines(1)
                  .textOverflow({ overflow: TextOverflow.Ellipsis })
                  .layoutWeight(1)

                Button('×')
                  .type(ButtonType.Normal)
                  .width(18)
                  .height(18)
                  .fontSize(12)
                  .fontColor('#9E9E9E')
                  .backgroundColor(Color.Transparent)
                  .opacity(this.activeIndex === idx || this.hoveredTab === idx ? 0.9 : 0)
                  .onClick(() => this.closeTab(idx))
              }
              .width(184)
              .height(38)
              .padding({ left: 12, right: 6 })
              .backgroundColor(
                this.activeIndex === idx
                  ? '#2C2C2C'
                  : (this.hoveredTab === idx ? '#262626' : '#1E1E1E'),
              )
              .border({ width: { right: 1 }, color: '#2C2C2C' })
              .onHover((isHover: boolean) => {
                this.hoveredTab = isHover ? idx : -1;
              })
              .onClick(() => {
                this.activeIndex = idx;
                this.syncActiveTabToRust();
              })
            }
          }, (tab: FigmaTabModel) => tab.id)

          Button('+')
            .type(ButtonType.Normal)
            .width(34)
            .height(38)
            .fontSize(15)
            .fontColor('#9E9E9E')
            .backgroundColor(Color.Transparent)
            .onClick(() => this.openUrlInTab(FIGMA_HOME_URL))
        }

        // Draggable empty titlebar spacer (drag to move window, double-click to maximize/restore)
        Blank()
          .layoutWeight(1)
          .height(38)
          .onTouch((e: TouchEvent) => {
            if (e.type === TouchType.Down) {
              this.startWindowDrag();
            }
          })
          .gesture(
            TapGesture({ count: 2 }).onAction(() => {
              this.toggleMaximizeWindow();
            }),
          )

        // Overflow menu + integrated PC window controls
        Row() {
          Button('⋯')
            .type(ButtonType.Normal)
            .width(36)
            .height(38)
            .fontSize(15)
            .fontColor('#9E9E9E')
            .backgroundColor(Color.Transparent)
            .bindMenu(this.OverflowMenu())

          Button('—')
            .type(ButtonType.Normal)
            .width(44)
            .height(38)
            .fontSize(11)
            .fontColor('#B3B3B3')
            .backgroundColor(Color.Transparent)
            .onClick(() => this.minimizeWindow())

          Button(this.isMaximized ? '❐' : '□')
            .type(ButtonType.Normal)
            .width(44)
            .height(38)
            .fontSize(11)
            .fontColor('#B3B3B3')
            .backgroundColor(Color.Transparent)
            .onClick(() => this.toggleMaximizeWindow())

          Button('×')
            .type(ButtonType.Normal)
            .width(44)
            .height(38)
            .fontSize(15)
            .fontColor(this.closeHovered ? '#FFFFFF' : '#B3B3B3')
            .backgroundColor(this.closeHovered ? '#E81123' : Color.Transparent)
            .onHover((isHover: boolean) => {
              this.closeHovered = isHover;
            })
            .onClick(() => this.closeWindow())
        }
      }
      .width('100%')
      .height(38)
      .backgroundColor('#1E1E1E')
      .border({ width: { bottom: 1 }, color: '#2C2C2C' })

      // Stack of ArkWeb instances (zero-reload tab switching)
      Stack() {
        ForEach(this.tabs, (tab: FigmaTabModel, idx: number) => {
          Web({ src: tab.url, controller: tab.controller })
            .width('100%')
            .height('100%')
            .visibility(this.activeIndex === idx ? Visibility.Visible : Visibility.None)
            .javaScriptAccess(true)
            .domStorageAccess(true)
            .databaseAccess(true)
            .fileAccess(true)
            .zoomAccess(false)
            .mixedMode(MixedMode.Compatible)
            .darkMode(WebDarkMode.Auto)
            .onControllerAttached(() => {
              tab.controller.setCustomUserAgent(WIN_USER_AGENT);
              if (this.hostBridge) {
                tab.controller.registerJavaScriptProxy(
                  this.hostBridge,
                  '__finnosOhos',
                  [
                    'getDesktopFontsJson',
                    'getFontFileBase64',
                    'openFileTab',
                    'openExternal',
                    'startAppAuth',
                    'finishAppAuth',
                    'resolveMcpEval',
                  ],
                );
              }
            })
            .onPageBegin(() => {
              tab.controller.runJavaScript(buildDesktopInitScript(tab.isHome)).catch(() => {});
            })
            .onTitleReceive((event) => {
              if (event && event.title) {
                const clean = event.title.replace(/\s*[–—-]\s*Figma\s*$/, '').trim() || 'Figma';
                tab.title = tab.isHome ? 'Home' : clean;
                this.tabs = [...this.tabs];
                this.syncActiveTabToRust();
              }
            })
            .onLoadIntercept((event) => {
              const reqUrl = event.data.getRequestUrl();
              if (tab.isHome && isFigmaFileUrl(reqUrl)) {
                this.openUrlInTab(reqUrl);
                return true;
              }
              if (reqUrl.startsWith('figma://')) {
                const norm = figmaOhos.normalizeFigmaUrl(reqUrl);
                if (norm) {
                  this.openUrlInTab(norm);
                }
                return true;
              }
              return false;
            })
            .onWindowNew((event) => {
              const target = event.targetUrl;
              if (target && target.includes('figma.com')) {
                this.openUrlInTab(target);
              } else if (target && (target.startsWith('http://') || target.startsWith('https://'))) {
                this.openInDefaultBrowser(target);
              }
              event.handler.setWebController(null);
            })
        }, (tab: FigmaTabModel) => tab.id)
      }
      .layoutWeight(1)
      .width('100%')
      .backgroundColor('#1E1E1E')
    }
    .width('100%')
    .height('100%')
    .backgroundColor('#1E1E1E')
    .onKeyEvent((event: KeyEvent) => {
      this.handlePcShortcut(event);
    })
  }
}
