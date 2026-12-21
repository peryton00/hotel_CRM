import { bootstrapApplication } from '@angular/platform-browser';
import { appConfig } from './app/app.config';
import { App } from './app/app';
import { initGlobalDoubleClickPrevention } from './app/core/utils/prevent-double-click';
import { initGlobalCustomSelects } from './app/core/utils/custom-select.util';

initGlobalDoubleClickPrevention();
initGlobalCustomSelects();

bootstrapApplication(App, appConfig).catch((err) => console.error(err));
