// Only application labels can be pixels. User text, values, images, URLs and
// content from other windows never reach the canvas.
const labels = new Set([
  'Plan', 'Suites', 'Runs', 'Assessment', 'Scope', 'Inventories', 'Schedule',
  'History', 'Implementation', 'Variants', 'Steps', 'Checks', 'Review',
  'Status', 'Case', 'Suite', 'Revision', 'Variant', 'Setup', 'Input', 'Action',
  'Check', 'Expected', 'Observed', 'Result', 'Cleanup', 'Evidence', 'Target',
  'Report', 'Details', 'Edit', 'Save', 'Cancel', 'Filter', 'Search', 'Run now',
]);

function visibleBox(element: HTMLElement, region: DOMRect) {
  const box = element.getBoundingClientRect();
  const x = Math.max(box.left, region.left);
  const y = Math.max(box.top, region.top);
  const width = Math.min(box.right, region.right) - x;
  const height = Math.min(box.bottom, region.bottom) - y;
  if (width < 4 || height < 4) return;
  if (element.closest('[hidden],[aria-hidden=true],[data-private],input[type=password]')) return;
  if (element.checkVisibility && !element.checkVisibility({ opacityProperty: true, visibilityProperty: true })) return;
  // Also omit controls hidden by a dialog or clipped out of a scroll container.
  const top = document.elementFromPoint(x + width / 2, y + height / 2);
  if (!top || !element.contains(top)) return;
  return { x: x - region.left, y: y - region.top, width, height };
}

/** Draw the visible workspace layout on demand, without capturing the screen. */
export function captureRegion(): string {
  const main = document.querySelector('main');
  if (!main) throw new Error('Open a product view to attach its layout.');
  if (main.closest('[inert]')) throw new Error('Use a wider screen to show the work area beside chat.');
  const area = main.getBoundingClientRect();
  const x = Math.max(0, area.left);
  const y = Math.max(0, area.top);
  const region = new DOMRect(x, y, Math.min(area.right, innerWidth) - x, Math.min(area.bottom, innerHeight) - y);
  if (region.width <= 0 || region.height <= 0) throw new Error('The work area is hidden.');
  const scale = Math.min(1, 1200 / region.width, 900 / region.height);
  const canvas = document.createElement('canvas');
  canvas.width = Math.ceil(region.width * scale);
  canvas.height = Math.ceil(region.height * scale);
  const context = canvas.getContext('2d');
  if (!context) throw new Error('This browser cannot create a layout image.');
  context.scale(scale, scale);
  const colors = getComputedStyle(main);
  const color = (name: string) => colors.getPropertyValue('--' + name);
  context.fillStyle = color('canvas');
  context.fillRect(0, 0, region.width, region.height);
  context.font = '13px sans-serif';
  context.textBaseline = 'middle';
  let count = 0;
  const elements = main.querySelectorAll<HTMLElement>(
    'h1,h2,h3,th,td,button,a,input,select,textarea,[role=tab],[role=option]',
  );
  for (const element of elements) {
    const box = visibleBox(element, region);
    if (!box) continue;
    const selected = element.closest('[aria-selected=true],[aria-current=page],.selected');
    context.fillStyle = color(selected ? 'selected' : 'panel');
    context.fillRect(box.x + 1, box.y + 1, box.width - 2, box.height - 2);
    context.fillStyle = color(selected ? 'selected-text' : 'panel-text');
    const label = element.matches('h1,h2,h3,th,button') ? element.innerText.trim() : '';
    if (labels.has(label) && box.width > 20) {
      context.fillText(label, box.x + 5, box.y + box.height / 2, box.width - 10);
    } else {
      // Fixed-size masks reveal neither the length nor the value of a field.
      context.fillRect(box.x + 3, box.y + box.height / 2 - 1, Math.min(32, box.width - 4), 2);
    }
    count++;
  }
  if (!count) throw new Error('No controls are visible. Open the work area and try again.');
  return canvas.toDataURL('image/png');
}
