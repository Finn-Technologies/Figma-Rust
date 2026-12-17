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
      // Integrate top tab bar into window chrome on PC / 2in1 OpenHarmony 6.1+ devices
      try {
        win.setWindowDecorVisible(false);
        win.setWindowBackgroundColor('#1E1E1E');
      } catch (_err) {
        // Non-PC form factors may ignore decor visibility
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
