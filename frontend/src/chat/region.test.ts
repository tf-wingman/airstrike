// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest';
import { captureRegion } from './region';

afterEach(() => {
  vi.restoreAllMocks();
  document.body.replaceChildren();
});

it('renders visible static labels and masks values in the work area', () => {
  document.body.innerHTML = `
    <button>Save</button>
    <main>
      <h1>Suites</h1>
      <button>Private name</button>
      <button hidden>Run now</button>
      <button data-private>Cancel</button>
      <input type="password" value="password">
      <button>Edit</button>
      <button>Search</button>
      <input value="private">
    </main>`;
  const main = document.querySelector('main')!;
  main.getBoundingClientRect = () => new DOMRect(0, 0, 200, 220);
  const controls = Array.from(main.children) as HTMLElement[];
  controls.forEach((control, i) => {
    control.innerText = control.textContent || '';
    control.getBoundingClientRect = () => new DOMRect(0, i === 6 ? 240 : 25 * i, 160, 24);
  });
  document.elementFromPoint = (_, y) => y === 137 ? main : controls[Math.floor(y / 25)];
  const ctx = { fillText: vi.fn(), fillRect: vi.fn(), scale: vi.fn() };
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(ctx as unknown as CanvasRenderingContext2D);
  vi.spyOn(HTMLCanvasElement.prototype, 'toDataURL').mockReturnValue('data:image/png;base64,image');
  expect(captureRegion()).toBe('data:image/png;base64,image');
  expect(ctx.fillText.mock.calls.map(([text]) => text)).toEqual(['Suites']);
  expect(ctx.fillRect).toHaveBeenCalledTimes(6); // background, three controls, two masks
});

it('does not fall back to a window capture when no workspace is visible', () => {
  expect(captureRegion).toThrow(/product view/);
  document.body.innerHTML = '<main></main>';
  expect(captureRegion).toThrow(/hidden/);
  document.body.innerHTML = '<div inert><main></main></div>';
  expect(captureRegion).toThrow(/wider screen/);
});
