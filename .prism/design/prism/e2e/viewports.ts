// Viewports for a feature's own phone test (UI-21, UI-29):
//
//   import { PHONE } from './support/viewports';
//   test.describe('phone', () => {
//     test.use(PHONE);
//     test('the main task finishes with taps only', async ({ page }) => { ... });
//   });
//
// PHONE is 390 x 844 with touch (a typical phone); NARROW is the smallest phone that must still work
// without sideways scrolling; WIDE is a desktop window.
export const PHONE = { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true } as const;
export const NARROW = { viewport: { width: 320, height: 568 }, hasTouch: true, isMobile: true } as const;
export const WIDE = { viewport: { width: 1280, height: 800 }, hasTouch: false, isMobile: false } as const;
