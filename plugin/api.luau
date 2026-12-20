--!strict
-- Keep only variable names in the plugin. Tern passes inherited values directly to Rust.
export type Metric = { label: string, value: number, unit: string, resets_at: number?, ends_at: number? }
local api = {}
local catalog: { { string } } = {
    { "openai", "OpenAI API", "조직 Admin API 키 · 오늘 비용" },
    { "cursor", "Cursor 팀", "팀 Admin API 키 · 오늘 사용 비용" },
    { "fireworks", "Fireworks", "API 키와 계정 slug · 오늘 비용", "ACCOUNT" },
    { "factory", "Factory / Droid", "Factory API 키 · 오늘 사용 크레딧" },
    { "factorylimits", "Factory / Droid 한도", "Factory API 키 · 5시간·주간·월간 한도" },
    { "opencodegousage", "OpenCode Go API", "OpenCode Go API 키 · 5시간·주간·월간" },
    { "zai", "z.ai / GLM", "GLM Coding Plan API 키 · 글로벌" },
    { "zaicn", "z.ai / GLM (중국)", "GLM Coding Plan API 키 · BigModel 중국" },
    { "zaidev", "z.ai / GLM (중국 Dev)", "GLM Coding Plan · Dev 전용 키" },
    { "minimax", "MiniMax M Plan", "MiniMax M Plan API 키 · 글로벌 5시간·주간" },
    { "minimaxcn", "MiniMax M Plan (중국)", "MiniMax M Plan API 키 · 중국 5시간·주간" },
    { "minimaxbalance", "MiniMax Admin (글로벌)", "Admin 키 · 글로벌 가용 잔액" },
    { "minimaxbalancecn", "MiniMax Admin (중국)", "Admin 키 · 중국 가용 잔액" },
    { "minimaxcost", "MiniMax 비용 (글로벌)", "Admin 키 · 어제 실결제액 (UTC)" },
    { "minimaxcostcn", "MiniMax 비용 (중국)", "Admin 키 · 어제 실결제액 (UTC)" },
    { "kimi", "Kimi Code (중국)", "Kimi Code 중국 키 · 단기·주간·월간 한도" },
    { "kimiintl", "Kimi Code (국제)", "Kimi Code 국제 키 · 단기·주간·월간 한도" },
    { "moonshot", "Moonshot / Kimi Open Platform", "국제 플랫폼(platform.kimi.ai) API 키" },
    { "moonshotcn", "Moonshot / Kimi Open Platform (중국)", "중국 플랫폼(platform.kimi.com) API 키" },
    { "synthetic", "Synthetic", "Synthetic API 키" },
    { "openrouter", "OpenRouter", "일반 API 키 · 키 한도와 기간별 사용액" },
    { "openroutercredits", "OpenRouter 크레딧", "관리 키 또는 조직 관리자가 만든 키 · 계정 잔액" },
    { "elevenlabs", "ElevenLabs", "user_read 권한이 있는 ElevenLabs API 키" },
    { "ollama", "Ollama Cloud", "Ollama Cloud API 키" },
    { "ollamausage", "Ollama Cloud 사용량", "Ollama Cloud API 키" },
    { "mimo", "Xiaomi MiMo Token Plan (중국)", "Token Plan 전용 tp- API 키" },
    { "mimosgp", "Xiaomi MiMo Token Plan (싱가포르)", "Token Plan 전용 tp- API 키" },
    { "mimoams", "Xiaomi MiMo 플랜 (유럽)", "유럽 Token Plan 전용 키" },
    { "mimobalance", "MiMo 잔액", "일반 API 키 · 잔액과 동결액" },
    { "mimobill", "MiMo 실결제액", "일반 API 키 · 이번 달 실결제액 (UTC)" },
    { "mimousage", "MiMo 요청량", "일반 API 키 · 이번 달 요청량 (UTC)" },
    { "mistral", "Mistral", "개인 키 · 조직 조회는 see_org_inference_usage 필요" },
    { "deepseek", "DeepSeek", "잔액 조회용 DeepSeek API 키" },
    { "deepinfra", "DeepInfra", "billing:read 권한이 있는 DeepInfra API 키" },
    { "venice", "Venice", "잔액·한도 조회용 Venice API 키" },
    { "groq", "Groq (Enterprise)", "Enterprise 지표 조회 키 · 요청·토큰 수" },
    { "deepgram", "Deepgram", "usage:read 권한이 있는 Deepgram API 키와 프로젝트 ID", "ACCOUNT" },
    { "soniox", "Soniox", "Usage and limits 권한이 있는 Soniox 조직 API 키" },
    { "poe", "Poe", "포인트 잔액 조회용 Poe API 키" },
    { "chutes", "Chutes", "구독 사용량을 조회할 수 있는 Chutes API 키" },
    { "chutesquotas", "Chutes PAYG 할당량", "종량제 키와 Chute ID · 잔여 할당량", "ACCOUNT" },
    { "neuralwatt", "Neuralwatt", "Neuralwatt 대시보드에서 만든 API 키" },
    { "clawrouter", "ClawRouter", "ClawRouter 정책 사용량을 읽을 수 있는 API 키" },
    { "zenmux", "ZenMux", "ZenMux Management API 키" },
    { "zenmuxpayg", "ZenMux PAYG 잔액", "ZenMux Management API 키 (PAYG 잔액 조회)" },
    { "aiand", "ai& 잔액", "billing 조회 권한이 있는 ai& 조직 API 키" },
    { "huggingface", "Hugging Face", "Billing read 권한이 있는 Hugging Face 토큰" },
    { "huggingfaceorg", "Hugging Face Org", "조직 청구 읽기 토큰과 조직명", "ACCOUNT" },
    { "huggingfacegpu", "Hugging Face ZeroGPU", "ZeroGPU 할당량을 조회할 수 있는 Hugging Face 토큰" },
    { "xai", "xAI", "Management 키와 Team ID · 팀 잔액", "ACCOUNT" },
    { "v0", "v0", "v0 Platform API 키" },
    { "hyper", "Charm Hyper", "Charm Hyper API 키" },
    { "futureagi", "Future AGI", "Future AGI API 키와 Secret 키", "SECRET" },
    { "devpass", "DevPass", "LLM Gateway 일반 API 키" },
    { "atlascloud", "Atlas Cloud", "계정 잔액 조회 권한이 있는 Atlas Cloud API 키" },
    { "vercel", "Vercel AI Gateway", "Vercel AI Gateway API 키" },
    { "xkiro", "xKiro", "xKiro API 키" },
    { "tavily", "Tavily", "Tavily API 키. 사용량 API는 10분에 10회 제한" },
    { "linkup", "Linkup", "Linkup API 키" },
    { "exa", "Exa", "Team Management가 활성화된 Exa 서비스 키와 대상 API 키 ID", "ACCOUNT" },
    { "sailresearch", "Sail Research", "조직 사용량·신용 조회가 가능한 Sail API 키" },
    { "sofya", "Sofya", "Sofya 계정 API 키" },
    { "fal", "fal", "billing:usage:read 권한이 있는 키" },
    { "flora", "FLORA", "워크스페이스 billing 권한 키와 ws_… 작업 공간 ID", "ACCOUNT" },
    { "munito", "Munito", "Read account data 권한이 있는 관리자 키" },
    { "claudeplatform", "Claude Platform", "조직 Admin 키 · 이번 달 비용" },
    { "abliteration", "abliteration.ai", "abliteration.ai API 키" },
    { "siliconflow", "SiliconFlow (국제)", "국제 계정 API 키. 중국 .cn API는 2026-08-14 종료됨" },
    { "tripo", "Tripo", "Tripo API 키" },
    { "trustedrouter", "TrustedRouter", "일반 API 키 · 한도와 사용량" },
    { "morse", "Morse", "Morse API 키" },
    { "meshy", "Meshy", "Meshy API 키" },
    { "xapi", "X API", "종량제 크레딧 · 앱 Bearer 토큰" },
    { "xposts", "X API Posts", "프로젝트 월간 게시물 조회량 · 앱 Bearer 토큰" },
    { "copilot", "GitHub Copilot", "개인 AI 크레딧 · Plan 읽기 토큰과 사용자명", "ACCOUNT" },
    { "copilotorg", "GitHub Copilot Org", "조직 AI 크레딧 · Administration 읽기 토큰과 조직명", "ACCOUNT" },
    { "copilotenterprise", "GitHub Copilot Enterprise", "기업 AI 크레딧 · 청구 읽기 앱 토큰과 기업 슬러그", "ACCOUNT" },
    { "perplexity", "Perplexity Computer", "조직 월간 크레딧 사용량 · Analytics 키, UTC 전날까지" },
    { "parallel", "Parallel", "선불 잔액 · balance:read 전용 Account API 액세스 토큰" },
    { "cline", "Cline 개인 잔액", "Cline API 키와 사용자 ID · 구독 한도 제외", "ACCOUNT" },
    { "clineorg", "Cline 조직 잔액", "Cline API 키와 조직 ID · 구독 한도 제외", "ACCOUNT" },
    { "devin", "Devin Enterprise", "Enterprise · ViewAccountConsumption · 어제 (PST)" },
    { "devinorg", "Devin 조직", "Enterprise · 조직 ID와 ViewOrgConsumption · 어제 (PST)", "ACCOUNT" },
    { "devinlocal", "Devin Desktop · Windsurf", "Analytics Read 또는 Use Local Analytics API · 시간당 1회" },
    { "kilo", "Kilo 개인", "Kilo 개인 PAT · 이번 달 (UTC)" },
    { "kiloorg", "Kilo 조직", "Kilo 조직 PAT와 조직 UUID · 이번 달 (UTC)", "ACCOUNT" },
    { "manus", "Manus", "Manus API 키 · 개인 또는 팀 공유 잔액" },
    { "manusteam", "Manus 팀", "팀 키 · 관리자 전체, 멤버 본인 · 이번 달" },
    { "stepfun", "StepFun Step Plan", "Step API 키 · 구독 크레딧과 만료일" },
    { "langdock", "Langdock 워크스페이스", "관리자 서비스 키 · BILLING_API · 기간 지출" },
    { "langdockuser", "Langdock 멤버", "BILLING_API 관리자 키와 멤버 ID · 추가 지출", "ACCOUNT" },
    { "langdockagent", "Langdock 에이전트", "BILLING_API 관리자 키와 에이전트 ID · 예산", "ACCOUNT" },
    { "langdockseats", "Langdock 좌석", "BILLING_API 관리자 키 · 모델 포함 상품 전용" },
    { "opencode", "OpenCode Console", "Usage 읽기 키 · 워크스페이스 7일 사용액" },
    { "opencodemember", "OpenCode 멤버", "Usage 읽기 키와 멤버·서비스 계정 ID · 7일", "ACCOUNT" },
    { "notion", "Notion AI 개인", "개인 PAT · 어제 시작한 세션 사용량 (UTC)" },
    { "qoder", "Qoder Cloud Agents", "개인 PAT (pt-) · 어제 집계분 (UTC+8)" },
    { "windsurfbilling", "Windsurf 기업 크레딧", "Devin Desktop Enterprise · Billing Read 전용 키" },
}
api.catalog = catalog

local function prefix(id: string): string
    return "TOKEN_JAR_" .. string.upper(id) .. "_"
end

function api.help(item: { string }): string
    local base = prefix(item[1])
    local names = base .. "KEY"
    if item[4] then names ..= ", " .. base .. item[4] end
    return names .. " 설정 후 Tern 호스트를 다시 시작하세요."
end

function api.mask(except: string?): { [string]: string }
    local env: { [string]: string } = {}
    for _, item in catalog do
        if item[1] == except then continue end
        local base = prefix(item[1])
        env[base .. "KEY"] = ""
        if item[4] then env[base .. item[4]] = "" end
    end
    return env
end

function api.blocked(status: string): boolean
    return status == "missing_key" or status == "missing_account" or status == "invalid_config"
        or status == "api_denied" or status == "hidden"
end

function api.transient(status: string): boolean
    return status == "rate_limited" or status == "service_busy" or status == "timed_out" or status == "failed"
end

function api.valid(items: any): boolean
    if type(items) ~= "table" or #items < 1 or #items > 12 then return false end
    for i = 1, #items do
        local m = items[i]
        if type(m) ~= "table" or type(m.label) ~= "string" or #m.label == 0 or #m.label > 100 or string.find(m.label, "%c")
            or type(m.unit) ~= "string" or #m.unit == 0 or #m.unit > 40 or string.find(m.unit, "%c")
            or type(m.value) ~= "number" or not (math.abs(m.value) < math.huge) then return false end
        if m.unit == "%" and (m.value < 0 or m.value > 100) then return false end
        for _, field in { "resets_at", "ends_at" } do
            local stamp = m[field]
            if stamp ~= nil and (type(stamp) ~= "number" or stamp % 1 ~= 0 or stamp <= 0 or stamp > 253402300799) then return false end
        end
    end
    return true
end

function api.text(m: Metric): string
    local number = if m.value % 1 == 0 then tostring(m.value) else string.format("%.8g", m.value)
    return number .. (if m.unit == "%" then "" else " ") .. m.unit
end

return api
