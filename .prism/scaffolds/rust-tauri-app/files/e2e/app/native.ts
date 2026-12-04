// A minimal WebDriver client for the REAL built app: `tauri-driver` starts the binary and
// WebKitWebDriver drives its window. Nothing here mocks Tauri or the backend.
// `npm run e2e:app` picks free ports and sets DRIVER_URL; run the suite through it.
const DRIVER = process.env.DRIVER_URL ?? '';
if (!DRIVER) throw new Error('DRIVER_URL is not set; run `npm run e2e:app`');
const ELEMENT_KEY = 'element-6066-11e4-a52e-4f735466cecf';

async function webdriver(method: string, path: string, body?: unknown): Promise<any> {
  const response = await fetch(`${DRIVER}${path}`, {
    method,
    headers: { 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const json = (await response.json()) as { value: any };
  if (!response.ok) {
    throw new Error(`${method} ${path} failed: ${JSON.stringify(json.value)}`);
  }
  return json.value;
}

export class App {
  private constructor(private readonly session: string) {}

  /** Start the built app (APP_BINARY) in a new WebDriver session. */
  static async launch(): Promise<App> {
    const application = process.env.APP_BINARY;
    if (!application) throw new Error('APP_BINARY is not set; run `npm run e2e:app`');
    const value = await webdriver('POST', '/session', {
      capabilities: { alwaysMatch: { 'tauri:options': { application } } },
    });
    return new App(value.sessionId as string);
  }

  private async find(testId: string): Promise<string | null> {
    return this.findCss(`[data-testid="${testId}"]`);
  }

  private async findCss(selector: string): Promise<string | null> {
    try {
      const value = await webdriver('POST', `/session/${this.session}/element`, {
        using: 'css selector',
        value: selector,
      });
      return value[ELEMENT_KEY] as string;
    } catch {
      return null;
    }
  }

  /** Wait until the element exists and return its WebDriver ID. */
  async waitFor(testId: string, timeoutMs = 15_000): Promise<string> {
    const deadline = Date.now() + timeoutMs;
    for (;;) {
      const id = await this.find(testId);
      if (id) return id;
      if (Date.now() > deadline) throw new Error(`timed out waiting for [data-testid=${testId}]`);
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
  }

  async click(testId: string): Promise<void> {
    const id = await this.waitFor(testId);
    await webdriver('POST', `/session/${this.session}/element/${id}/click`, {});
  }

  /** Click the first element that matches a CSS selector (for example `.p-sheet [data-cmd="view.notes"]`). */
  async clickCss(selector: string, timeoutMs = 15_000): Promise<void> {
    const deadline = Date.now() + timeoutMs;
    for (;;) {
      const id = await this.findCss(selector);
      if (id) {
        await webdriver('POST', `/session/${this.session}/element/${id}/click`, {});
        return;
      }
      if (Date.now() > deadline) throw new Error(`timed out waiting for ${selector}`);
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
  }

  /** True when the element exists and is shown (a hidden bottom bar item is not). */
  async isDisplayed(testId: string): Promise<boolean> {
    const id = await this.find(testId);
    if (!id) return false;
    return (await webdriver('GET', `/session/${this.session}/element/${id}/displayed`)) as boolean;
  }

  /** Run a script in the page and return what it returns. */
  async evaluate<T>(script: string): Promise<T> {
    return (await webdriver('POST', `/session/${this.session}/execute/sync`, {
      script: `return (${script});`,
      args: [],
    })) as T;
  }

  /** Resize the real window (WebDriver "Set Window Rect"); returns the size the window took. */
  async resize(width: number, height: number): Promise<{ width: number; height: number }> {
    const rect = await webdriver('POST', `/session/${this.session}/window/rect`, { width, height });
    return { width: rect.width as number, height: rect.height as number };
  }

  async text(testId: string): Promise<string> {
    const id = await this.waitFor(testId);
    return (await webdriver('GET', `/session/${this.session}/element/${id}/text`)) as string;
  }

  /** Wait until the element's text equals `expected` (the backend answers asynchronously). */
  async waitForText(testId: string, expected: string, timeoutMs = 15_000): Promise<void> {
    const deadline = Date.now() + timeoutMs;
    let last = '';
    for (;;) {
      last = await this.text(testId);
      if (last === expected) return;
      if (Date.now() > deadline) {
        throw new Error(`[data-testid=${testId}] shows "${last}", expected "${expected}"`);
      }
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
  }

  async close(): Promise<void> {
    await webdriver('DELETE', `/session/${this.session}`).catch(() => undefined);
  }
}
