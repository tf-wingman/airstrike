import { expect, test, type Page } from '@playwright/test'
import type { Message, SendMessage } from '../src/generated'
import { first, login, principal, second, service } from './fixture'

const table =
  '/#/targets/' + first + '/matrix//' + encodeURIComponent(JSON.stringify({ matrix: 'delivery' }))
const command = 'Turn on this button in this matrix'
const label = /Acknowledge request .*format=HTML/
async function workspace(page: Page) {
  const fixture = await service(page, [], undefined, (def) => {
    def.dimensions.push({ key: 'format', name: 'Format', values: ['PDF', 'HTML'] })
    def.matrices = [
      {
        key: 'delivery',
        name: 'Delivery',
        description: 'Request receipts',
        dimensions: ['os', 'format'],
        values: {},
        columns: ['behavior:ack'],
        variants: ['PDF', 'HTML'].map((format) => ({
          config: { os: 'test', format },
          cells: { 'behavior:ack': 'off' },
        })),
      },
    ]
  })
  const sent: SendMessage[] = []
  const history: Message[] = []
  await page.route('**/targets/' + first + '/messages*', async (route) => {
    const request = route.request()
    if (request.method() === 'GET') return route.fulfill({ json: history })
    expect(request.headers()['idempotency-key']).toBeTruthy()
    const body: SendMessage = request.postDataJSON()
    sent.push(body)
    const now = new Date().toISOString()
    const receipt: Message = {
      id: crypto.randomUUID(),
      role: 'user',
      actor: principal,
      target_id: first,
      agent: body.agent,
      model: '',
      effort: '',
      status: 'completed',
      reply_to: null,
      content: body.content,
      created_at: now,
      updated_at: now,
      error: '',
    }
    history.push(receipt, {
      ...receipt,
      id: crypto.randomUUID(),
      role: 'assistant',
      reply_to: receipt.id,
      content: 'Ticked Acknowledge request.',
    })
    return route.fulfill({ json: receipt })
  })
  await login(page)
  const panel = page.locator('#chat-sidebar')
  const message = panel.getByRole('textbox', { name: 'Message' })
  const toggle = page.locator('#chat-toggle')
  return { ...fixture, sent, panel, message, toggle }
}

for (const width of [360, 1440])
  test('selects a saved control without mutating the grid at ' + width + 'px', async ({ page }) => {
    await page.setViewportSize({ width, height: 820 })
    const { failures, requests, sent, panel, message, toggle } = await workspace(page)
    await page.goto(table)
    const cell = page.getByRole('checkbox', { name: label })
    await expect(cell).not.toBeChecked()
    await toggle.click()
    await expect(panel.getByText('Document service', { exact: true })).toBeVisible()
    await message.fill(command)
    await expect(panel.getByRole('button', { name: 'Apply' })).toBeDisabled()
    await panel.getByRole('button', { name: 'Pick', exact: true }).click()
    await page
      .getByRole('button', { name: /^Select cell for chat .*Acknowledge request .*format=HTML/ })
      .dblclick()
    await expect(panel.getByRole('group', { name: 'Chat context' })).toContainText('Format=HTML')
    await expect(message).toHaveValue(command)
    await expect(panel.getByText('Tick 1 cell. No run starts.')).toBeVisible()
    await expect(page.locator('td[data-chat-selected]')).toHaveCount(1)
    await expect(page.locator('td[data-changed]')).toHaveCount(0)
    expect(sent).toHaveLength(0)
    await panel.getByRole('button', { name: 'Tick', exact: true }).click()
    await expect(panel.getByText('Direct control')).toBeVisible()
    expect(sent).toEqual([
      {
        content: command,
        agent: 'coordinator',
        action: 'enable',
        view: {
          target_id: first,
          revision: 1,
          page: 'matrix',
          kind: 'cell',
          key: 'delivery',
          config: { os: 'test', format: 'HTML' },
          column: 'behavior:ack',
          from: 'off',
          dirty: false,
        },
      },
    ])
    await panel.getByRole('button', { name: 'Collapse chat' }).click()
    await expect(cell).not.toBeChecked() // The fixture has not published a new revision.
    expect(requests.filter((r) => r.method !== 'GET' && !r.path.endsWith('/preview'))).toEqual([])
    expect(failures).toEqual([])
  })

test('preserves drafts across views and legacy links without leaking them to another Target', async ({
  page,
}) => {
  const { failures, sent, panel, message } = await workspace(page)
  await page.goto('/#/targets/' + first + '/chat/coordinator')
  await expect(page).toHaveURL(new RegExp(first + '/overview$'))
  await expect(panel).toBeVisible()
  await message.fill('Draft about the current Target')
  const handle = panel.getByRole('separator', { name: 'Resize chat' })
  const width = await panel.evaluate((el) => el.clientWidth)
  await handle.press('ArrowLeft')
  await expect.poll(() => panel.evaluate((el) => el.clientWidth)).toBeGreaterThan(width)
  await page.getByRole('link', { name: 'Hosts & resources' }).click()
  await expect(panel.getByRole('group', { name: 'Chat context' })).toContainText(
    'Hosts & resources',
  )
  await message.press('Escape')
  await expect(panel).toBeHidden()
  await page.keyboard.press('Control+Shift+l')
  await expect(message).toHaveValue('Draft about the current Target')
  await page.getByRole('button', { name: /Switch Target/ }).click()
  await page.getByRole('option', { name: /Reader/ }).click()
  await expect(page).toHaveURL(new RegExp(second + '/overview$'))
  await expect(panel.getByText('Reader', { exact: true })).toBeVisible()
  await expect(panel.getByText('Document service', { exact: true })).toHaveCount(0)
  await expect(message).toHaveValue('')
  await expect(message).toHaveJSProperty('readOnly', true)
  expect(sent).toHaveLength(0)
  expect(failures).toEqual([])
})

test('collapses navigation when resizing chat leaves too little workspace', async ({ page }) => {
  await page.setViewportSize({ width: 1260, height: 835 })
  const { panel, toggle } = await workspace(page)
  await toggle.click()
  const grip = panel.getByRole('separator', { name: 'Resize chat' })
  const link = page.getByRole('link', { name: 'Spec matrices' })
  const menu = page.getByRole('button', { name: 'Navigation' })
  await expect(link).toBeVisible()
  await grip.press('End')
  await expect(link).toBeHidden()
  await expect(menu).toBeVisible()
  const main = page.getByRole('main')
  expect(await main.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1)
  await menu.click()
  await link.click()
  await expect(page).toHaveURL(/\/matrix/)
  await grip.press('Home')
  await expect(link).toBeVisible()
  await expect(menu).toBeHidden()
})

test('keeps unsaved decisions local and never sends a stale control to the Agent', async ({
  page,
}) => {
  const { failures, sent, panel, message } = await workspace(page)
  await page.goto(table)
  const cell = page.getByRole('checkbox', { name: label })
  await cell.click()
  await cell.click({ modifiers: ['Alt'] })
  await message.fill(command)
  await expect(panel.getByText('Save or discard your matrix edits first.')).toBeVisible()
  await expect(panel.getByRole('button', { name: 'Apply' })).toBeDisabled()
  await message.press('Control+Enter')
  await expect(cell).toBeChecked()
  await expect(page.locator('td[data-changed]')).toHaveCount(1)
  await page.getByRole('button', { name: 'Discard', exact: true }).click()
  await expect(cell).not.toBeChecked()
  await expect(panel.getByRole('button', { name: 'Tick', exact: true })).toBeEnabled()
  await expect(message).toHaveValue(command)
  await cell.click()
  await expect(panel.getByRole('button', { name: 'Apply' })).toBeDisabled()
  expect(sent).toHaveLength(0)
  expect(failures).toEqual([])
})
