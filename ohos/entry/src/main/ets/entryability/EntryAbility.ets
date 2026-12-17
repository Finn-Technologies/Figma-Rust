import { AbilityConstant, UIAbility, Want } from '@kit.AbilityKit';
import { window } from '@kit.ArkUI';
import { hilog } from '@kit.PerformanceAnalysisKit';
import figmaOhos from 'libfigma_ohos.so';

const DOMAIN = 0x0000;
const TAG = 'FigmaFinnOS';

export default class EntryAbility extends UIAbility {
  private mainWindow: window.Window | null = null;

  onCreate(want: Want, _launchParam: AbilityConstant.LaunchParam): void {
    AppStorage.setOrCreate('abilityContext', this.context);
    AppStorage.setOrCreate('isMaximized', false);
    this.handleIncomingWant(want);
  }

  onNewWant(want: Want, _launchParam: AbilityConstant.LaunchParam): void {
    this.handleIncomingWant(want);
  }

  private handleIncomingWant(want: Want): void {
    const uri = want.uri;
    if (!uri) {
      return;
    }
    const normalized = figmaOhos.normalizeFigmaUrl(uri);
    if (normalized) {
      hilog.info(DOMAIN, TAG, 'Incoming deep link: %{public}s', normalized);
      AppStorage.setOrCreate('pendingDeepLink', normalized);
    }
  }

  onWindowStageCreate(windowStage: window.WindowStage): void {
    windowStage.getMainWindow().then((win: window.Window) => {
      this.mainWindow = win;
      AppStorage.setOrCreate('mainWindow', win);

      // OpenHarmony PC (2in1) native desktop chrome:
      // Hide separate OS titlebar and reserve 38vp for our integrated Figma tab bar
      try {
        win.setWindowDecorVisible(false);
        win.setWindowDecorHeight(38);
        win.setWindowBackgroundColor('#1E1E1E');
        win.resize(1440, 900).catch(() => {});
        win.on('windowStatusChange', (status: window.WindowStatusType) => {
          AppStorage.setOrCreate(
            'isMaximized',
            status === window.WindowStatusType.MAXIMIZE ||
              status === window.WindowStatusType.FULL_SCREEN,
          );
        });
      } catch (err) {
        hilog.warn(DOMAIN, TAG, 'PC window setup warning: %{public}s', JSON.stringify(err));
      }
    }).catch((err: Error) => {
      hilog.warn(DOMAIN, TAG, 'getMainWindow failed: %{public}s', err.message);
    });

    windowStage.loadContent('pages/Index', (err) => {
      if (err.code) {
        hilog.error(DOMAIN, TAG, 'Failed to load Index page: %{public}s', JSON.stringify(err));
      }
    });
  }
}
