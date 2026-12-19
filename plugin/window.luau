--!strict
-- The host launches the CLI. Only the originating window can order its tab.
local function place(cx: WindowCx, request: { tab: number, pane: number })
    for _, tab in cx.session:tabs() do
        if tab.id == request.tab and tab.pane == request.pane then
            if tab.position ~= 1 then cx.layout:order_tab(tab.id, 1) end
            return true
        end
    end
    return false
end

local function prompt(cx: WindowCx, key: string, request: any, value: string)
    cx:prompt({ value = value, placeholder = request.title .. " 표시 이름 · 최대 12자",
        action = "저장" }):next(function(answer, _, nextCx)
        local current = tern.kv.get(key)
        if not current or current.token ~= request.token or current.done then return end
        local name = if answer then answer:match("^%s*(.-)%s*$") else nil
        if name and (name:find("%c") or (utf8.len(name) or 13) > 12) then
            if nextCx then
                nextCx:toast("warning", "표시 이름은 줄바꿈 없이 12자까지 입력하세요.")
                prompt(nextCx, key, request, name)
                return
            end
            name = nil
        end
        tern.kv.set(key, { token = request.token, done = true, value = name })
    end)
end

tern.route.link(function(link: LinkRequest, cx: WindowCx): RouteDecision?
    local rename = link.url:match("^tern%-token%-jar:rename/(%a+)$")
    if rename then
        local key = "rename:" .. rename
        local request = tern.kv.get(key)
        if request and not request.done and (not request.window or request.window == cx:window_key()) then
            prompt(cx, key, request, request.label)
        end
        return { handled = true }
    end
    local provider = link.url:match("^tern%-token%-jar:add/(%a+)$")
    if not provider then return nil end
    -- Never take a tab ID from a URL. Events and layout updates can arrive out of order.
    local request = tern.kv.get("addTab:" .. provider)
    if request and request.window == cx:window_key() and os.time() - request.at < 5 then
        if not place(cx, request) then
            tern.timer(150, function(nextCx)
                if nextCx then place(nextCx, request) end
            end)
        end
    end
    return { handled = true }
end)
