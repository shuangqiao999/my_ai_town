import type {
  ClientMsg,
  Climate,
  GameModeChoice,
  GameModeAction,
  PhysiologySwitches,
  ReelView,
  ServerMsg,
  WorldBehavior,
  WorldRisk,
  WorldSettingsState,
  WorldTendency,
} from './protocol'
import { $, button, el, query } from './dom'
import { newId } from './ids'
import { gameIcon, iconLabel } from './game/icons'
import type { createModelSession } from './models/session'
import { isTouch } from './platform'

export const DEFAULT_WORLDVIEW = '这是一个宁静的小镇。居民相互认识，各自安排日常生活。'

const DEFAULT_BEHAVIOR: WorldBehavior = {
  conflict: 'default',
  insult: 'default',
  property: 'default',
  deception: 'default',
  romance: 'default',
  risk: 'balanced',
}
const TENDENCY_OPTIONS: [WorldTendency, string][] = [
  ['forbid', '禁止'],
  ['default', '默认'],
  ['allow', '允许'],
  ['encourage', '鼓励'],
]
const RISK_OPTIONS: [WorldRisk, string][] = [
  ['self_first', '自保优先'],
  ['balanced', '平衡'],
  ['bold', '冒险'],
]
const BEHAVIOR_FIELDS: { key: keyof WorldBehavior; label: string }[] = [
  { key: 'conflict', label: '冲突/肢体对抗' },
  { key: 'insult', label: '辱骂/挑衅' },
  { key: 'property', label: '抢夺/偷窃/勒索财物' },
  { key: 'deception', label: '权谋/欺骗/挑拨/背叛' },
  { key: 'romance', label: '爱情/亲密/和解' },
]
const TENDENCY_LABELS: Record<string, string> = Object.fromEntries(TENDENCY_OPTIONS)
const RISK_LABELS: Record<string, string> = Object.fromEntries(RISK_OPTIONS)

function normalizeBehavior(value?: Partial<WorldBehavior> | null): WorldBehavior {
  return {
    conflict: value?.conflict ?? DEFAULT_BEHAVIOR.conflict,
    insult: value?.insult ?? DEFAULT_BEHAVIOR.insult,
    property: value?.property ?? DEFAULT_BEHAVIOR.property,
    deception: value?.deception ?? DEFAULT_BEHAVIOR.deception,
    romance: value?.romance ?? DEFAULT_BEHAVIOR.romance,
    risk: value?.risk ?? DEFAULT_BEHAVIOR.risk,
  }
}

function sameBehavior(a: WorldBehavior, b: WorldBehavior): boolean {
  return BEHAVIOR_FIELDS.every(({ key }) => a[key] === b[key]) && a.risk === b.risk
}

function behaviorSummary(behavior: WorldBehavior): string {
  const parts = BEHAVIOR_FIELDS.map(
    ({ key, label }) => `${label}：${TENDENCY_LABELS[behavior[key]] ?? behavior[key]}`
  )
  parts.push(`风险态度：${RISK_LABELS[behavior.risk] ?? behavior.risk}`)
  return parts.join(' · ')
}

/** 世界观面板在哪儿打开：电脑和手机都是地图左上角的「世界观」（菜单里也有） */
export function townEntryHint() {
  return '点左上角的「世界观」'
}

/** 一个世界设定控制器，同时服务首次进入的世界观对话框、时钟牌下的世界状态标签和世界观面板，
 *  后端是唯一状态来源。 */
export function createWorldSettings(
  send: (msg: ClientMsg) => void,
  mapName: string,
  onChanged: () => void,
  /** 游戏界面 */
  game: boolean,
  /** 一句话建镇时的世界观建议（townWorldview.ts）；有的话代替默认的世界观 */
  suggested = ''
) {
  const fallback = suggested || DEFAULT_WORLDVIEW
  let state: WorldSettingsState | undefined
  /** 录下的几卷和正在录的那一卷；连上后读一次，之后跟着广播更新 */
  let recordings: { reels: ReelView[]; live?: string } | undefined
  let online = false
  let pending: { id: string; done: (ok: boolean, message: string) => void } | undefined
  const listeners = new Set<() => void>()
  /** 新世界还没设世界观时先问它：返回 true 表示由它接手（开局向导），不弹首次对话框 */
  let firstRun: (() => boolean) | null = null
  let skippedFirstRun = ''
  let awaitingSettings = true
  const flag = document.createElement('button')
  flag.id = 'world-mode'
  flag.className = 'world-mode'
  flag.textContent = '读取世界设定…'
  // 挂在时钟牌下面，和断线、全镇暂停的提示排在一起
  $('hud-flags').append(flag)
  const dialog = document.createElement('dialog')
  dialog.className = 'world-setup'
  dialog.id = 'world-setup'
  dialog.innerHTML = `<form><p class="eyebrow">开始一个新世界</p><h1></h1><p>写给村民看的背景，他们会照着生活。可以先用默认的，以后${townEntryHint()}改。</p>
    <label for="first-worldview">世界观</label><textarea id="first-worldview" rows="7" maxlength="6000"></textarea>
    <p class="hint">世界观决定村民怎么想、怎么说，变不出小镇里没有的东西。</p>
    <p class="world-save-status" role="status">正在读取世界设定…</p><div class="world-setup-actions"><a href="./">返回选择小镇</a><button type="submit" class="primary">保存世界观</button></div></form>`
  query(dialog, 'h1').textContent = mapName
  query(dialog, 'h1').tabIndex = -1
  // 还没连上模型时的「还差一步」：可以先写世界观，连上之后村民才会开始思考
  const modelHint = el('div', '', 'model-prompt world-model')
  modelHint.hidden = true
  query(dialog, 'h1').after(modelHint)
  let models: ReturnType<typeof createModelSession> | null = null
  const syncModelHint = () => {
    modelHint.hidden = models?.connected() !== false || !!state?.mock
  }
  const first = query<HTMLTextAreaElement>(dialog, 'textarea')
  first.value = fallback
  const firstButton = query<HTMLButtonElement>(dialog, 'button')
  const firstStatus = query(dialog, '[role=status]')
  dialog.addEventListener('cancel', (e) => e.preventDefault())
  document.body.append(dialog)
  function notify() {
    const ready = online && !awaitingSettings && state?.ready
    flag.textContent = !online
      ? '正在重新连接…'
      : !state
        ? '读取世界设定…'
        : !state.ready
          ? state.prefab_setup
            ? '开局尚未完成'
            : '待设置世界观'
          : state.mock
            ? '测试模式'
            : 'AI 自主生活'
    if (game) iconLabel(flag, 'spark', flag.textContent ?? '世界设定', true)
    // 只在不寻常的状态下显示这个标签；正常的 AI 自主生活不占地方。
    // 断开时也不显示：时钟牌下的连接状态和地图上的提示已经写了正在重新连接
    const normal = online && !!state?.ready && !state.mock
    flag.hidden = !game && (normal || !online)
    flag.title = state?.mock
      ? '固定回复 · 测试模式：村民用固定回复，不调用模型。点开看这一局的设定'
      : state?.ready
        ? '点开看这一局的设定：世界观、规则'
        : state?.prefab_setup
          ? '继续开局设置，完成后才能推进时间'
          : '设置世界观后才能推进时间'
    document
      .querySelectorAll<HTMLButtonElement>('#speeds button')
      .forEach((b) => (b.disabled = !ready))
    firstButton.disabled = !online || awaitingSettings || !state || !!pending
    if (
      online &&
      !awaitingSettings &&
      state &&
      !state.ready &&
      !dialog.open &&
      (skippedFirstRun === state.world_id || !firstRun?.())
    ) {
      // 对话框打开时会自动聚焦第一个输入框：触屏上那会立刻弹出键盘、盖住「保存世界观」，改成先聚焦标题
      query(dialog, 'h1').toggleAttribute('autofocus', isTouch())
      dialog.showModal()
    }
    if (state?.ready && dialog.open) dialog.close()
    syncModelHint()
    for (const listener of listeners) listener()
  }
  type Done = (ok: boolean, message: string) => void
  /** 世界观、生理开关与化身神力共用一个回执通道：同一时间只允许一个保存请求。 */
  function submit(
    build: (current: WorldSettingsState, requestId: string) => ClientMsg,
    done: Done
  ) {
    if (!online || awaitingSettings || !state) {
      done(false, '未连接，未保存')
      return
    }
    if (pending) {
      done(false, '正在保存，请等待回执')
      return
    }
    const id = newId()
    pending = { id, done }
    notify()
    send(build(state, id))
  }
  /** 陌生环境开关：世界观面板规则的第一项，切换就保存；显示值始终来自后端回读 */
  function strangersSwitch() {
    const root = el('section', '', 'physiology-switches town-rule')
    const row = el('label', '', 'physiology-row')
    const input = el('input')
    input.type = 'checkbox'
    input.id = 'town-strangers'
    input.setAttribute('role', 'switch')
    row.htmlFor = input.id
    const description = el('small')
    const text = el('span', '', 'physiology-text')
    text.append(el('b', '村民初来乍到'), description)
    row.append(input, text)
    const status = el('p', '', 'physiology-status')
    status.setAttribute('role', 'status')
    root.append(
      row,
      el(
        'p',
        '适合荒岛、野地这类新地方。切换就保存；世界会暂停，村民重新观察。',
        'physiology-note'
      ),
      status
    )
    function render() {
      input.checked = !!state?.strangers
      input.disabled = !state || !online || !!pending
      row.classList.toggle('off', !input.checked)
      description.textContent = input.checked
        ? '只知道眼下所在的地方和家，别处要顺着路走过去才知道。'
        : '知道每个地方在哪、能做什么。'
    }
    input.addEventListener('change', () => {
      status.textContent = '正在保存…'
      submit(
        (current, id) => ({
          type: 'set_strangers',
          request_id: id,
          world_id: current.world_id,
          enabled: input.checked,
        }),
        (ok, message) => {
          status.textContent = ok ? `✓ ${message}` : message
          render()
        }
      )
      render()
    })
    listeners.add(render)
    render()
    return root
  }
  function save(text: string, revision: number, done: Done, behavior?: WorldBehavior) {
    if (!text.trim()) {
      done(false, '请填写世界观')
      return
    }
    submit(
      (current, id) => ({
        type: 'set_worldview',
        request_id: id,
        world_id: current.world_id,
        expected_revision: revision,
        text,
        ...(behavior ? { behavior } : {}),
      }),
      done
    )
  }
  query<HTMLFormElement>(dialog, 'form').onsubmit = (event) => {
    event.preventDefault()
    if (!state) return
    firstStatus.textContent = '正在保存…'
    save(first.value, state.revision, (ok, message) => {
      firstStatus.textContent = message
      if (ok) first.value = fallback
    })
  }
  return {
    state: () => state,
    online: () => online && !awaitingSettings,
    controlGameMode(command: GameModeAction, done: Done) {
      submit(
        (current, id) => ({
          type: 'game_mode_control',
          world_id: current.world_id,
          request_id: id,
          command,
        }),
        done
      )
    },
    /** 开局向导保存世界观；回执同首次对话框 */
    saveWorldview(text: string, done: Done) {
      if (!state) done(false, '还没读到世界设定')
      else save(text, state.revision, done)
    },
    setFirstRun(handler: (() => boolean) | null) {
      firstRun = handler
      notify()
    },
    /** 只跳过这一局；保留入口，重置或重连到新世界后仍能重新开局。 */
    skipFirstRun() {
      skippedFirstRun = state?.world_id ?? ''
      notify()
    },
    /** 接上小镇的模型配置：没连上模型时，首次对话框里提示一句并能当场连上 */
    setModels(session: ReturnType<typeof createModelSession>) {
      models = session
      const badge = el('span', '', 'mp-badge')
      badge.append(gameIcon('spark', true))
      const actions = el('div', '', 'mp-actions')
      actions.append(
        button(
          '连接模型',
          () =>
            void session.connect({
              title: '连接一个模型',
              text: '居民靠大模型思考。选一个模型服务，填上你在那里申请的密钥。密钥只保存在这台设备上。',
              dismiss: '取消',
              confirm: '测试并保存',
            }),
          'mp-go'
        )
      )
      modelHint.replaceChildren(
        badge,
        el('b', '还差一步：连接一个模型'),
        el('span', '可以先写世界观；连上模型后，村民才会开始思考。', 'mp-text'),
        actions
      )
      session.subscribe(syncModelHint)
      syncModelHint()
    },
    defaultWorldview: fallback,
    /** 一句话建镇时的世界观建议；没有时为空串 */
    suggestedWorldview: suggested,
    saving: () => !!pending,
    /** 设定、连接或保存状态变化时回调；返回取消函数 */
    subscribe(listener: () => void) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    savePhysiology(switches: PhysiologySwitches, revision: number, done: Done) {
      submit(
        (current, id) => ({
          type: 'set_physiology',
          request_id: id,
          world_id: current.world_id,
          expected_revision: revision,
          switches,
        }),
        done
      )
    },
    /** 打开玩法（预制小镇开局时用）；回执同其他设定 */
    saveGameMode(choice: GameModeChoice, done: Done) {
      submit(
        (current, id) => ({
          type: 'set_game_mode',
          request_id: id,
          world_id: current.world_id,
          game_mode: choice,
        }),
        done
      )
    },
    /** 录下的几卷和正在录的那一卷；还没读到时为空 */
    recordings: () => recordings,
    /** 打开或关掉录像：切换就保存，不带修订号，世界不暂停 */
    saveRecording(enabled: boolean, done: Done) {
      submit(
        (current, id) => ({
          type: 'set_recording',
          request_id: id,
          world_id: current.world_id,
          enabled,
        }),
        done
      )
    },
    /** 删掉录完的一卷 */
    deleteRecording(reel: string, done: Done) {
      submit(
        (current, id) => ({
          type: 'delete_recording',
          request_id: id,
          world_id: current.world_id,
          reel,
        }),
        done
      )
    },
    /** 打开或关掉化身神力：切换就保存，不带修订号，世界不暂停 */
    saveMiracles(enabled: boolean, done: Done) {
      submit(
        (current, id) => ({
          type: 'set_miracles',
          request_id: id,
          world_id: current.world_id,
          enabled,
        }),
        done
      )
    },
    /** 改气候：切换就保存，不带修订号，世界不暂停 */
    saveClimate(climate: Climate, done: Done) {
      submit(
        (current, id) => ({
          type: 'set_climate',
          request_id: id,
          world_id: current.world_id,
          climate,
        }),
        done
      )
    },
    /** 时钟牌下的世界状态标签（待设置世界观、测试模式）点开世界观面板 */
    setOpenTown(open: () => void) {
      flag.onclick = open
    },
    strangersSwitch,
    connected() {
      online = true
      awaitingSettings = true
      send({ type: 'get_world_settings' })
      send({ type: 'get_recordings' })
      notify()
    },
    disconnected() {
      online = false
      if (pending) {
        pending.done(false, '连接断开，保存结果尚未确认；重新连接后读取当前设定')
        pending = undefined
      }
      firstStatus.textContent = '连接断开，请等待重新连接。'
      notify()
    },
    handleMsg(msg: ServerMsg) {
      if (msg.type === 'world_reset') {
        state = undefined
        awaitingSettings = true
        if (dialog.open) dialog.close()
        if (pending) {
          const done = pending.done
          pending = undefined
          done(false, '世界已重置，旧请求已取消')
        }
        first.value = fallback
        send({ type: 'get_world_settings' })
        send({ type: 'get_recordings' })
        notify()
      }
      if (msg.type === 'recordings') {
        recordings = { reels: msg.reels, live: msg.live }
        notify()
        return true
      }
      if (msg.type === 'world_settings') {
        awaitingSettings = false
        if (state && state.world_id !== msg.state.world_id) {
          if (dialog.open) dialog.close()
          first.value = fallback
          if (pending) {
            const done = pending.done
            pending = undefined
            done(false, '世界已更换，旧请求已取消')
          }
        }
        if (
          state &&
          (state.world_id !== msg.state.world_id || state.revision !== msg.state.revision)
        )
          onChanged()
        state = msg.state
        if (!state.ready) firstStatus.textContent = '世界已暂停。保存后，点左上角的 ▶ 开始运行。'
        notify()
        return true
      }
      if (msg.type === 'world_settings_saved') {
        if (msg.request_id === pending?.id) {
          const done = pending.done
          pending = undefined
          done(msg.ok, msg.message)
          notify()
        }
        return true
      }
      // 保存命令没能执行（格式错误、命令过多）时回的是通用错误
      if (msg.type === 'error' && pending && msg.request_id === pending.id) {
        const done = pending.done
        pending = undefined
        done(false, msg.message)
        notify()
        return true
      }
      return false
    },
    /** 世界观面板里的世界观：平时只读，点「编辑」就地改。草稿只在本地；修订号变了但世界观没变
     *  （生理、神力也共用修订号）时草稿照旧能存，世界观在别处真改过了才提醒。 */
    worldviewSection() {
      const root = el('section', '', 'town-section town-worldview')
      const caption = el('div', '', 'town-caption')
      const edit = button('编辑', () => startEditing(), 'town-link')
      caption.append(el('h3', '世界观'), edit)
      const view = el('p', '', 'town-worldview-text')
      const behaviorView = el('p', '', 'town-worldview-text town-hint')
      const form = el('div', '', 'town-worldview-form')
      const label = el('label', '世界观', 'nb-sr-only')
      const text = el('textarea')
      text.id = 'town-worldview'
      text.rows = 9
      text.maxLength = 6000
      text.spellcheck = false
      label.htmlFor = text.id
      let draftBehavior: WorldBehavior = { ...DEFAULT_BEHAVIOR }
      const selects: Partial<Record<keyof WorldBehavior, HTMLSelectElement>> = {}
      const behaviorRows = BEHAVIOR_FIELDS.map(({ key, label }) => {
        const row = el('label', '', 'physiology-row')
        const textWrap = el('span', '', 'physiology-text')
        textWrap.append(el('b', label))
        const select = el('select')
        for (const [value, text] of TENDENCY_OPTIONS) {
          const option = el('option', text)
          option.value = value
          select.append(option)
        }
        select.onchange = () => {
          draftBehavior = { ...draftBehavior, [key]: select.value as WorldTendency }
          render()
        }
        selects[key] = select
        row.append(textWrap, select)
        return row
      })
      const riskRow = el('label', '', 'physiology-row')
      const riskWrap = el('span', '', 'physiology-text')
      riskWrap.append(el('b', '风险态度'))
      const riskSelect = el('select')
      for (const [value, text] of RISK_OPTIONS) {
        const option = el('option', text)
        option.value = value
        riskSelect.append(option)
      }
      riskSelect.onchange = () => {
        draftBehavior = { ...draftBehavior, risk: riskSelect.value as WorldRisk }
        render()
      }
      selects.risk = riskSelect
      riskRow.append(riskWrap, riskSelect)
      const actions = el('div', '', 'town-actions')
      const cancelButton = button('放弃', () => discard())
      const saveButton = button('保存', () => submitText(), 'primary')
      actions.append(cancelButton, saveButton)
      form.append(
        label,
        text,
        el(
          'p',
          '世界观是最高行为规则，会覆盖角色人设、旧教训和默认礼貌；不会生成道具，也不会改写饥饿、疾病等生理与内核机制。',
          'town-hint'
        ),
        el('p', '行为倾向（冲突/辱骂/抢夺/权谋/亲密等结构化规则）：', 'town-hint'),
        ...behaviorRows,
        riskRow,
        actions
      )
      const note = el('p', '改了会暂停世界、取消旧安排，居民按新的世界规则重新想。', 'town-hint')
      const status = el('p', '', 'town-status')
      status.setAttribute('role', 'status')
      root.append(caption, view, behaviorView, form, note, status)
      let base = '',
        baseBehavior = { ...DEFAULT_BEHAVIOR },
        revision = -1,
        world = '',
        editing = false
      const dirty = () =>
        editing && (text.value !== base || !sameBehavior(draftBehavior, baseBehavior))
      function render() {
        view.hidden = editing
        behaviorView.hidden = editing
        form.hidden = !editing
        edit.hidden = editing
        const locked = !online || !state || !!pending
        edit.disabled = locked
        text.disabled = locked
        for (const select of Object.values(selects)) if (select) select.disabled = locked
        for (const { key } of BEHAVIOR_FIELDS) {
          const select = selects[key]
          if (select) select.value = draftBehavior[key]
        }
        riskSelect.value = draftBehavior.risk
        saveButton.disabled = locked || !text.value.trim() || !dirty()
        cancelButton.disabled = !!pending
      }
      function read() {
        const clean = text.value === base
        base = state?.worldview ?? ''
        baseBehavior = normalizeBehavior(state?.behavior)
        revision = state?.revision ?? -1
        world = state?.world_id ?? ''
        if (!editing || clean) text.value = base
        if (!editing) draftBehavior = { ...baseBehavior }
        view.textContent = base || '还没有写世界观'
        behaviorView.textContent = behaviorSummary(baseBehavior)
        render()
      }
      function startEditing() {
        editing = true
        text.value = base
        draftBehavior = { ...baseBehavior }
        status.textContent = ''
        render()
        text.focus()
      }
      /** 放弃草稿，顺手读一遍后端现在的世界观（在别处改过时看到的就是新的） */
      function discard() {
        editing = false
        status.textContent = ''
        read()
      }
      function submitText() {
        status.textContent = '正在保存…'
        save(
          text.value,
          revision,
          (ok, message) => {
            if (ok) {
              editing = false
              read()
            }
            status.textContent = message
            render()
          },
          { ...draftBehavior }
        )
        render()
      }
      text.oninput = render
      listeners.add(() => {
        if (state && world !== state.world_id) {
          // 换了世界（重置）：旧草稿作废
          editing = false
          status.textContent = ''
          read()
          return
        }
        if (state && revision !== state.revision) {
          if (!dirty()) read()
          else if (
            state.worldview === base &&
            sameBehavior(normalizeBehavior(state.behavior), baseBehavior)
          )
            revision = state.revision
          else if (!pending)
            status.textContent = '世界观在别处改过了；你的草稿还在，点「放弃」看新的。'
        }
        render()
      })
      read()
      return {
        el: root,
        isDirty: dirty,
        discard,
      }
    },
  }
}
export type WorldSettingsController = ReturnType<typeof createWorldSettings>
