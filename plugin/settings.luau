--!strict
-- The host owns usage and preferences. Each open block owns only its navigation.
local card = require("./card")
local quota = require("./quota")
local ui = tern.ui
export type Service = {
    state: quota.State, icon: string, summary: string,
    dispatch: (WidgetActionEvent, EffectCx, quota.State) -> (),
}
type Screen = { remote: boolean, query: string, selected: Service?, detail: quota.State?, opened: boolean? }
local mounted: { [number]: BlockCx } = {}
local settings = {}

function settings.refresh()
    for _, cx in mounted do cx:render() end
end

local function row(children: { Node }): Node
    return ui.node("row", { gap = "sm", align = "center", wrap = true }, children)
end

local function note(text: string): Node
    return ui.text({ ui.span(text, "muted") })
end

local function button(label: string, action: string, primary: boolean?): Node
    return ui.button(label, { size = "sm", variant = if primary then "primary" else "default", actions = { click = action } })
end

local function status(state: quota.State): string
    if state.pending then return state.pending end
    if not state.enabled then return "조회 꺼짐" end
    if state.busy then return "조회 중" end
    if state.issue then return quota.message(state, state.issue) end
    if #state.accounts == 0 then return if state.spec.manual then "직접 조회" else "다음 조회 대기 중" end
    if state.single then return quota.summary(state).text end
    return "계정 " .. #state.accounts .. "개"
end

local function matching(services: { Service }, query: string): { Service }
    local matches: { Service } = {}
    for _, enabled in { true, false } do
        for _, service in services do
            local s = service.state
            if s.enabled == enabled and string.find(string.lower(s.title .. " " .. s.spec.cli), string.lower(query), 1, true) then
                table.insert(matches, service)
            end
        end
    end
    return matches
end

local function choose(screen: Screen, service: Service?)
    if service ~= screen.selected then screen.detail = nil end
    screen.selected = service
end

local function detailState(screen: Screen, service: Service): quota.State
    local view = table.clone(service.state)
    local old = screen.detail
    view.managing, view.index, view.page = true, 1, 1
    view.renaming, view.removing, view.expanded = false, false, false
    if old and old.enabled and view.enabled and not view.pending then
        local account = old.accounts[old.index]
        local index = if account then table.find(view.accounts, account) else nil
        if index and account then
            local data = account.snapshot
            local pages = if data then math.max(1, math.ceil(#data.windows / card.perPage)) else 1
            view.index, view.page, view.expanded = index, math.min(old.page, pages), old.expanded
            view.renaming, view.removing = old.renaming, old.removing and not view.statusLine
        end
    end
    screen.detail = view
    return view
end

local function actionId(view: quota.State, item: WidgetCardRow, action: WidgetCardButton): string
    return view.provider .. ":" .. (item.id or "") .. ":" .. action.id .. ":" .. action.label
end

local function controls(view: quota.State): { WidgetCardRow }
    local rows: { WidgetCardRow } = {}
    local content = card.content(view).card
    if not content then return rows end
    for _, item in content do
        if item.id == "status" and not view.renaming and not view.removing then continue end
        if item.id == "manage" and view.issue == "package_error" then continue end
        if item.id == "issue" then continue end
        table.insert(rows, item)
    end
    return rows
end

local function detail(screen: Screen, service: Service): Node
    local view = detailState(screen, service)
    local children: { Node } = { ui.text(service.summary) }
    if view.issue and not view.pending then
        table.insert(children, ui.text({ ui.span(quota.message(view, view.issue), "warning") }))
    end
    local spec = view.spec
    if spec.api then
        table.insert(children, note(spec.note or ""))
    elseif spec.localHint then
        table.insert(children, note(spec.localHint))
    elseif not view.pending and (not view.enabled or view.issue == "login_required" or view.issue == "missing_cli") then
        local command = spec.login or spec.probe
        if command then
            table.insert(children, note(spec.note or if view.provider == "augment" then "Node.js와 Auggie 0.x가 필요합니다."
                else "이 호스트에서 CLI에 로그인한 계정만 조회합니다."))
            table.insert(children, ui.text({ ui.span(if spec.probe then "연결 확인  " else "로그인  ", "muted"), ui.span(command, "code") }))
        else
            table.insert(children, note("이 호스트에서 " .. spec.cli .. " CLI를 설치하고 로그인하세요."))
        end
    end
    for _, item in controls(view) do
        if item.id == "divider" then
            table.insert(children, ui.node("rule", {}))
            continue
        end
        local parts: { Node } = {}
        local text = item.text or ""
        if item.label then table.insert(parts, ui.text({ ui.span(item.label, "strong") })) end
        if item.id == "service" then
            if view.enabled then table.insert(parts, note(text)) end
        elseif text ~= "" then
            local tone = if item.tone == "warn" then "warning" else item.tone
            table.insert(parts, ui.text({ ui.span(text, tone) }))
        end
        if item.actions then
            for _, action in item.actions do
                table.insert(parts, button(action.label, actionId(view, item, action), action.id == "enable"))
            end
        end
        table.insert(children, row(parts))
    end
    if view.enabled and not view.pending and quota.canRefresh(view) then
        table.insert(children, row({ button("새로고침", "refresh:" .. view.provider) }))
    end
    return ui.card(view.title, children, { key = view.provider, icon = service.icon, grow = 1, basis = 0,
        meta = if view.issue or view.pending or (view.single and #view.accounts > 0) then nil else status(view) })
end

local function render(screen: Screen, cx: BlockCx, services: { Service }): BlockView
    local matches = matching(services, screen.query)
    if not screen.selected then choose(screen, matches[1]) end
    local selected = screen.selected
    local narrow = cx.cols < 82
    local active = 0
    for _, service in services do if service.state.enabled then active += 1 end end
    local header = row({ ui.text({ ui.span("Token Jar", "title"), ui.span("   프로바이더 관리", "muted") }),
        ui.node("col", { grow = 1 }), ui.button("위젯 편집", { icon = "sliders", actions = { click = "widgets" } }) })
    local nodes: { Node } = { header }
    if screen.remote then table.insert(nodes, note("원격 호스트에서 조회하고 로그인합니다.")) end
    if narrow and selected and screen.opened then
        table.insert(nodes, row({ ui.button("목록으로", { icon = "arrow-left", keys = { "esc" }, actions = { click = "back" } }) }))
        table.insert(nodes, ui.col({ detail(screen, selected) }))
        return { main = ui.col(nodes) }
    end
    local search: { Node } = { ui.node("input", { key = "query", text = screen.query, placeholder = "서비스 검색",
        aria = "서비스 검색", icon = "search", grow = 1, basis = 0, variant = "field", cursor = utf8.len(screen.query) }) }
    if screen.query ~= "" then table.insert(search, button("검색 지우기", "clear")) end
    local rows: { TableRow } = {}
    for _, service in matches do
        local s = service.state
        local account = s.accounts[1]
        local errorState = s.issue ~= nil or (s.spec.api and account and account.status ~= "ok" and account.status ~= "hidden" and account.status ~= "checking")
        local mark = if s.busy then "accent" elseif errorState then "warning" elseif s.enabled then "success" else nil
        local text = if narrow and errorState then "확인 필요" elseif s.enabled then status(s)
            else { ui.span(if narrow then "꺼짐" else service.summary, "muted") }
        table.insert(rows, { id = s.provider, cells = {
            { text = s.title, icon = service.icon },
            { text = text, dot = mark },
        } })
    end
    local total = active .. "/" .. #services .. " 켜짐"
    local list = ui.table({ { id = "name", head = "서비스", priority = 2 },
        { id = "status", head = if narrow then total else "상태 및 제공 항목  ·  " .. total, grow = 1, priority = 1 } },
        rows, { selectable = true, selected = if selected then selected.state.provider else nil, empty = "일치하는 서비스가 없습니다." })
    local sidebar = ui.node("col", { key = "providers", gap = "md", basis = if narrow or not selected then 1 else 0.46 }, { row(search), list })
    local body = { sidebar }
    if not narrow and selected then table.insert(body, detail(screen, selected)) end
    table.insert(nodes, ui.node("row", { key = "body", gap = "lg", align = "start" }, body))
    table.insert(nodes, note("하단 바에 표시할 서비스는 위젯 편집에서 배치하세요."))
    return { main = ui.col(nodes), dock = ui.col({ ui.text({ ui.span("↑ ↓", "key"), ui.span(" 선택    ", "muted"),
        ui.span("Enter", "key"), ui.span(" 상세 보기    ", "muted"), ui.span("Esc", "key"), ui.span(" 검색 지우기", "muted") }) }) }
end

local function handle(screen: Screen, ev: UiEvent, cx: BlockCx)
    local service, act = screen.selected, ev.act
    if not service or not act then return end
    local view = detailState(screen, service)
    local function dispatch(id: string, command: string)
        service.dispatch({ widget = view.provider, row = id, act = command, window = ev.window }, cx, view)
    end
    if act == "refresh:" .. view.provider then return dispatch("status", "refresh") end
    -- Recheck the current rows so a late click cannot target a different account or service.
    for _, item in controls(view) do
        if not item.actions then continue end
        for _, action in item.actions do
            if item.id and action.id ~= "done" and actionId(view, item, action) == act then
                dispatch(item.id, action.id)
                return
            end
        end
    end
end

function settings.define(services: { Service })
    local def: BlockDef<Screen> = {
        font = "sans",
        init = function(cx, args)
            mounted[cx.pane] = cx
            return { remote = args[1] == "remote", query = "" }
        end,
        unmount = function(_, cx) mounted[cx.pane] = nil end,
        title = function() return "Token Jar 설정" end,
        view = function(screen, cx) return render(screen, cx, services) end,
        event = function(screen, ev, cx)
            if ev.ev == "focus" and ev.id then cx:frame({ { "focus", ev.id } }); return end
            if ev.ev == "select" or ev.ev == "activate" then
                for _, service in matching(services, screen.query) do
                    if ev.item == service.state.provider then
                        screen.opened = true
                        return choose(screen, service)
                    end
                end
            end
            if ev.ev ~= "action" then return end
            if ev.act == "widgets" then
                cx:open("tern-token-jar:widgets")
            elseif ev.act == "back" then
                screen.opened = false
            elseif ev.act == "clear" then
                screen.query = ""
            else
                handle(screen, ev, cx)
            end
        end,
        key = function(screen, key, cx)
            if key.ctrl or key.meta or key.alt then return false end
            if key.name == "escape" then
                if cx.cols < 82 and screen.opened then screen.opened = false else screen.query = "" end
            elseif cx.cols < 82 and screen.opened then return false
            elseif key.name == "enter" then
                screen.opened = screen.selected ~= nil
            elseif key.name == "up" or key.name == "down" then
                local matches = matching(services, screen.query)
                if #matches == 0 then return false end
                local index = if screen.selected then table.find(matches, screen.selected) or 1 else 1
                choose(screen, matches[math.clamp(index + (if key.name == "up" then -1 else 1), 1, #matches)])
            elseif key.name == "backspace" then
                screen.query = string.sub(screen.query, 1, (utf8.offset(screen.query, -1) or 1) - 1)
                screen.opened = false
                choose(screen, nil)
            elseif key.text and not key.text:find("%c") and #screen.query + #key.text <= 80 then
                screen.query ..= key.text
                screen.opened = false
                choose(screen, nil)
            else return false end
            return true
        end,
    }
    tern.block.define("settings", def)
end

return settings
