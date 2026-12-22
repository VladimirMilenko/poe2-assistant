-- Glue between the gear helper and Path of Building (PoE2), loaded after PoB's HeadlessWrapper.lua.
-- Uses only PoB's public-ish internals (the same calls its own UI makes); PoB files are not modified.
local dkjson = require("dkjson")

Bridge = {}

local MAIN_SLOTS = { "Weapon 1", "Weapon 2", "Helmet", "Body Armour", "Gloves", "Boots", "Amulet", "Ring 1", "Ring 2", "Belt" }
local MAIN = {}
for _, s in ipairs(MAIN_SLOTS) do MAIN[s] = true end

-- Output fields we report (PoB names). Missing / non-finite values are dropped.
local OUT_KEYS = {
	"Life", "LifeUnreserved", "EnergyShield", "Mana", "ManaUnreserved", "Spirit", "SpiritUnreserved", "Ward",
	"Str", "Dex", "Int", "ReqStr", "ReqDex", "ReqInt",
	"FireResist", "ColdResist", "LightningResist", "ChaosResist",
	"FireResistOverCap", "ColdResistOverCap", "LightningResistOverCap", "ChaosResistOverCap",
	"Armour", "Evasion", "BlockChance", "SpellBlockChance", "TotalEHP", "PhysicalMaximumHitTaken", "FireMaximumHitTaken",
	"ColdMaximumHitTaken", "LightningMaximumHitTaken", "ChaosMaximumHitTaken",
	"LifeRegenRecovery", "ManaRegenRecovery", "EffectiveMovementSpeedMod", "MovementSpeedMod",
	"TotalDPS", "CombinedDPS", "FullDPS", "TotalDot", "AverageHit", "AverageDamage", "Speed", "CritChance", "CritMultiplier", "HitChance", "ManaCost",
}

local function finite(v) return type(v) == "number" and v == v and v ~= math.huge and v ~= -math.huge end
local function pick(out)
	local t = {}
	if not out then return t end
	for _, k in ipairs(OUT_KEYS) do if finite(out[k]) then t[k] = out[k] end end
	return t
end

-- Same steps as BuildClass:OnFrame when buildFlag is set, without depending on UI frames/popups.
local function recalc()
	wipeGlobalCache()
	build.outputRevision = build.outputRevision + 1
	build.buildFlag = false
	build.calcsTab:BuildOutput()
	build.configTab.calcFunc, build.configTab.calcBase = build.calcsTab:GetMiscCalculator()
end

local function itemSummary(item)
	if not item then return nil end
	local lines = {}
	for _, l in ipairs(item.implicitModLines or {}) do lines[#lines + 1] = { text = l.line, kind = "implicit" } end
	for _, l in ipairs(item.runeModLines or {}) do lines[#lines + 1] = { text = l.line, kind = "rune" } end
	for _, l in ipairs(item.explicitModLines or {}) do lines[#lines + 1] = { text = l.line, kind = "explicit" } end
	local req = item.requirements or {}
	return {
		name = item.name, title = item.title, baseName = item.baseName, type = item.type, rarity = item.rarity,
		primarySlot = item.GetPrimarySlot and item:GetPrimarySlot() or nil,
		req = { level = req.level or 0, str = req.strMod or req.str or 0, dex = req.dexMod or req.dex or 0, int = req.intMod or req.int or 0 },
		lines = lines,
	}
end

local function newItem(raw)
	local item = new("Item"):Item((raw:gsub("\r", "")))
	if not item.base then return nil, "Path of Building could not recognise this item's base type." end
	return item
end

function Bridge.state()
	local specs, sets, skillSets = {}, {}, {}
	for i, spec in ipairs(build.treeTab.specList) do specs[#specs + 1] = { id = i, title = spec.title or ("Tree " .. i) } end
	for _, id in ipairs(build.itemsTab.itemSetOrderList) do
		local s = build.itemsTab.itemSets[id]
		sets[#sets + 1] = { id = id, title = s.title or "Default" }
	end
	local mainSkill
	local env = build.calcsTab.mainEnv
	if env and env.player and env.player.mainSkill and env.player.mainSkill.activeEffect then
		mainSkill = env.player.mainSkill.activeEffect.grantedEffect.name
	end
	local equipped = {}
	for _, slotName in ipairs(MAIN_SLOTS) do
		local slot = build.itemsTab.slots[slotName]
		local item = slot and build.itemsTab.items[slot.selItemId]
		if item then equipped[slotName] = itemSummary(item) end
	end
	return {
		level = build.characterLevel, className = build.spec.curClassName, ascendancy = build.spec.curAscendClassName,
		activeSpec = build.treeTab.activeSpec, specs = specs, itemSets = sets, activeItemSet = build.itemsTab.activeItemSetId,
		mainSkill = mainSkill, stats = pick(build.calcsTab.mainOutput), equipped = equipped,
		pointsUsed = build.spec.allocNodes and (function() local n = 0 for _ in pairs(build.spec.allocNodes) do n = n + 1 end return n end)() or nil,
	}
end

function Bridge.load(a)
	loadBuildFromXML(a.xml, "helper")
	return Bridge.state()
end

function Bridge.configure(a)
	if a.spec and build.treeTab.specList[a.spec] then build.treeTab:SetActiveSpec(a.spec) end
	if a.itemSet and build.itemsTab.itemSets[a.itemSet] then build.itemsTab:SetActiveItemSet(a.itemSet) end
	if a.level then
		build.characterLevel = math.min(math.max(math.floor(a.level), 1), 100)
		build.characterLevelAutoMode = false
	end
	recalc()
	return Bridge.state()
end

-- Replace the build's gear with the player's real items. items = { [slotName] = rawText }.
function Bridge.equip(a)
	local itemsTab = build.itemsTab
	local errors = {}
	if a.clear then
		for _, slotName in ipairs(MAIN_SLOTS) do
			local slot = itemsTab.slots[slotName]
			if slot and slot.selItemId ~= 0 and not a.items[slotName] then slot:SetSelItemId(0) end
		end
	end
	for slotName, raw in pairs(a.items or {}) do
		if MAIN[slotName] then
			local item, err = newItem(raw)
			if item then
				itemsTab:AddItem(item, true)
				itemsTab.slots[slotName]:SetSelItemId(item.id)
			else
				errors[slotName] = err
			end
		end
	end
	itemsTab:PopulateSlots()
	recalc()
	local st = Bridge.state()
	st.errors = errors
	return st
end

-- PoB's own item comparison: stats of the whole character with the item swapped in.
function Bridge.compare(a)
	local item, err = newItem(a.raw)
	if not item then return { error = err } end
	local itemsTab = build.itemsTab
	local slots = {}
	if a.slot then slots = { a.slot }
	else
		local primary = item:GetPrimarySlot()
		if primary == "Ring 1" then slots = { "Ring 1", "Ring 2" } else slots = { primary } end
	end
	local calcFunc, baseOut = build.calcsTab:GetMiscCalculator()
	local results = {}
	for _, slotName in ipairs(slots) do
		local valid = itemsTab:IsItemValidForSlot(item, slotName)
		local out = calcFunc({ repSlotName = slotName, repItem = item })
		local cur = itemsTab.slots[slotName] and itemsTab.items[itemsTab.slots[slotName].selItemId]
		results[#results + 1] = { slot = slotName, valid = valid, stats = pick(out), current = itemSummary(cur) }
	end
	return { item = itemSummary(item), base = pick(baseOut), results = results }
end

-- What each unique mod on your gear is worth: for every unique you wear, your stats with that one mod removed,
-- and the skills that mod grants (gone with it). Rares need no breakdown: their mods are what the comparison counts.
local function skillNames(item)
	local names = {}
	for _, g in ipairs(item and item.grantedSkills or {}) do
		local e = data.skills[g.skillId]
		names[#names + 1] = e and e.name or g.skillId
	end
	return names
end
function Bridge.uniqueMods()
	local itemsTab = build.itemsTab
	local calcFunc, baseOut = build.calcsTab:GetMiscCalculator()
	local res = { base = pick(baseOut), slots = {} }
	for _, slotName in ipairs(MAIN_SLOTS) do
		local slot = itemsTab.slots[slotName]
		local cur = slot and itemsTab.items[slot.selItemId]
		if cur and cur.rarity == "UNIQUE" then
			local had = skillNames(cur)
			local mods = {}
			for i, l in ipairs(cur.explicitModLines or {}) do
				local ok, copy = pcall(function()
					local c = new("Item"):Item(cur:BuildRaw())
					table.remove(c.explicitModLines, i)
					c:BuildAndParseRaw()
					return c
				end)
				if ok and copy then
					local left = {}
					for _, n in ipairs(skillNames(copy)) do left[n] = true end
					local lost = {}
					for _, n in ipairs(had) do if not left[n] then lost[#lost + 1] = n end end
					mods[#mods + 1] = { text = l.line, without = pick(calcFunc({ repSlotName = slotName, repItem = copy })), skills = lost }
				end
			end
			res.slots[slotName] = { name = cur.title or cur.name, skills = had, mods = mods }
		end
	end
	return res
end

-- For each slot: stats with the current item, with the slot empty, and with an "ideal" item (optional).
-- a.slots = { [slotName] = { ideal = rawText|nil } }
function Bridge.evaluateSlots(a)
	local calcFunc, baseOut = build.calcsTab:GetMiscCalculator()
	local res = { base = pick(baseOut), slots = {} }
	for slotName, spec in pairs(a.slots or {}) do
		if MAIN[slotName] then
			local entry = { empty = pick(calcFunc({ repSlotName = slotName })) }
			if spec.ideal then
				local item = newItem(spec.ideal)
				if item then entry.ideal = pick(calcFunc({ repSlotName = slotName, repItem = item })) end
			end
			res.slots[slotName] = entry
		end
	end
	return res
end

-- Highest level of a gem usable at the given character level (from PoB's gem data).
local function maxGemLevel(gemData, charLevel)
	local ge = gemData and gemData.grantedEffect
	if not ge or not ge.levels then return nil end
	local best
	for lvl, info in pairs(ge.levels) do
		local req = info.levelRequirement or 0
		if type(lvl) == "number" and req <= charLevel and (not best or lvl > best) then best = lvl end
	end
	return best
end

-- Skills, passives and gear of the loaded character in a comparable form.
function Bridge.details()
	local groups = {}
	for i, g in ipairs(build.skillsTab.socketGroupList) do
		local gems = {}
		for _, gi in ipairs(g.gemList or {}) do
			local ge = gi.gemData and gi.gemData.grantedEffect
			local lvlInfo = ge and ge.levels and ge.levels[gi.level or 1]
			gems[#gems + 1] = {
				name = gi.nameSpec, level = gi.level, quality = gi.quality, enabled = gi.enabled ~= false,
				support = (ge and ge.support) and true or false,
				maxLevel = maxGemLevel(gi.gemData, build.characterLevel),
				reqLevel = lvlInfo and lvlInfo.levelRequirement or 0, -- character level needed for this gem at this level/tier
			}
		end
		groups[#groups + 1] = { index = i, label = g.label, enabled = g.enabled ~= false, slot = g.slot, gems = gems, main = (i == build.mainSocketGroup),
			fromItem = g.source ~= nil }
	end
	local nodes, ids, counts = {}, {}, { normal = 0, notable = 0, keystone = 0, ascendancy = 0 }
	for id, node in pairs(build.spec.allocNodes) do
		if node.type ~= "ClassStart" and node.type ~= "AscendClassStart" then
			ids[#ids + 1] = id
			if node.ascendancyName then counts.ascendancy = counts.ascendancy + 1
			elseif node.type == "Keystone" then counts.keystone = counts.keystone + 1
			elseif node.type == "Notable" then counts.notable = counts.notable + 1
			else counts.normal = counts.normal + 1 end
			if node.type == "Notable" or node.type == "Keystone" or node.ascendancyName then
				local sd = {}
				for _, l in ipairs(node.sd or {}) do sd[#sd + 1] = l end
				nodes[#nodes + 1] = { id = id, name = node.dn, type = node.type, ascendancy = node.ascendancyName, stats = sd }
			end
		end
	end
	local items = {}
	for _, slotName in ipairs(MAIN_SLOTS) do
		local slot = build.itemsTab.slots[slotName]
		local item = slot and build.itemsTab.items[slot.selItemId]
		if item then items[slotName] = { raw = item:BuildRaw(), summary = itemSummary(item) } end
	end
	return { level = build.characterLevel, groups = groups, mainSocketGroup = build.mainSocketGroup, nodes = nodes, nodeIds = ids, counts = counts, items = items }
end

-- Stats if the given passive nodes were added (or removed), one calculation per node.
-- a = { add = {ids...}, remove = {ids...} }
function Bridge.nodeImpact(a)
	local calcFunc, baseOut = build.calcsTab:GetMiscCalculator()
	local res = { base = pick(baseOut), add = {}, remove = {}, path = {}, pathStats = {}, pathIds = {} }
	for _, id in ipairs(a.add or {}) do
		local node = build.spec.nodes[tonumber(id)] or build.spec.nodes[id]
		if node then
			res.add[tostring(id)] = pick(calcFunc({ addNodes = { [node] = true } }))
			-- realistic cost: allocate the whole path from your current tree to this node
			if node.path and #node.path > 0 then
				local set, ids = {}, {}
				for _, pn in ipairs(node.path) do set[pn] = true; ids[#ids + 1] = pn.id end
				res.path[tostring(id)] = #node.path
				res.pathIds[tostring(id)] = ids
				res.pathStats[tostring(id)] = pick(calcFunc({ addNodes = set }))
			end
		end
	end
	for _, id in ipairs(a.remove or {}) do
		local node = build.spec.allocNodes[tonumber(id)] or build.spec.allocNodes[id]
		if node then res.remove[tostring(id)] = pick(calcFunc({ removeNodes = { [node] = true } })) end
	end
	return res
end

-- What-if: socket a skill group (PoB paste format), make it the main skill, measure, then revert.
function Bridge.skillImpact(a)
	local st = build.skillsTab
	local before = pick(build.calcsTab.mainOutput)
	local prevMain = build.mainSocketGroup
	local prevCount = #st.socketGroupList
	st:PasteSocketGroup(a.text)
	local newIndex = #st.socketGroupList
	if newIndex == prevCount then return { error = "PoB did not accept the skill group." } end
	build.mainSocketGroup = newIndex
	build.calcsTab.input.skill_number = newIndex
	recalc()
	local after = pick(build.calcsTab.mainOutput)
	table.remove(st.socketGroupList, newIndex)
	build.mainSocketGroup = prevMain
	build.calcsTab.input.skill_number = prevMain
	recalc()
	return { before = before, after = after }
end

-- Import PoE2's in-game build planner format (.build JSON) with PoB's own importers (tree + skills),
-- then equip items already converted to PoB item text by the caller. a = { json = string, items = { [slot] = raw }, mainSkill = n }
function Bridge.importBuildFile(a)
	local BuildExportPoE2 = require("Modules.BuildExportPoE2")
	local buildTable, _, err = dkjson.decode(a.json)
	if type(buildTable) ~= "table" then error("Invalid .build file: " .. tostring(err)) end
	newBuild()
	local unknownPassives, disconnected, foundAsc = BuildExportPoE2.ImportTree(build.spec, buildTable)
	build.spec.title = type(buildTable.name) == "string" and buildTable.name or nil
	local skillsTab = build.skillsTab
	local skillSet = skillsTab.skillSets[skillsTab.activeSkillSetId]
	local unknownGems = BuildExportPoE2.ImportSkills(skillsTab, skillSet, buildTable)
	-- apply "Level 20, 20% Quality" from the file to the active gem of each group
	local i = 0
	for _, skill in ipairs(buildTable.skills or {}) do
		local group = skillSet.socketGroupList[i + 1]
		if group and group.gemList[1] then
			i = i + 1
			local txt = type(skill.additional_text) == "string" and skill.additional_text or ""
			local lvl, q = txt:match("Level (%d+)"), txt:match("(%d+)%% Quality")
			for gi, gem in ipairs(group.gemList) do
				if gi == 1 and lvl then gem.level = tonumber(lvl) end
				if gi == 1 and q then gem.quality = tonumber(q) end
			end
			skillsTab:ProcessSocketGroup(group)
		end
	end
	skillsTab.socketGroupList = skillSet.socketGroupList
	build.mainSocketGroup = a.mainSkill or 1
	build.calcsTab.input.skill_number = build.mainSocketGroup
	local equip = Bridge.equip({ items = a.items or {} })
	equip.warnings = {
		unknownPassives = unknownPassives, disconnected = disconnected, foundAscendancy = foundAsc, unknownGems = unknownGems,
	}
	return equip
end

-- Import a character from the PoE API JSON (what PoB's "Import from account" downloads) using PoB's own importer.
-- Then pick the main skill as the socket group with the highest DPS (PoB does not choose one on import).
function Bridge.loadCharacter(a)
	local data, _, err = dkjson.decode(a.json)
	if type(data) ~= "table" then error("Invalid character JSON: " .. tostring(err)) end
	local char = data.character or data
	newBuild()
	local importTab = build.importTab
	if importTab.controls.charImportTreeClearJewels then importTab.controls.charImportTreeClearJewels.state = true end
	if importTab.controls.charImportItemsClearItems then importTab.controls.charImportItemsClearItems.state = true end
	if importTab.controls.charImportItemsClearSkills then importTab.controls.charImportItemsClearSkills.state = true end
	if char.passives then importTab:ImportPassiveTreeAndJewels(char) end
	importTab:ImportItemsAndSkills(char)
	if char.level then build.characterLevel = char.level; build.characterLevelAutoMode = false end
	recalc()
	-- choose main skill by DPS
	local best, bestDps = build.mainSocketGroup, -1
	for i, g in ipairs(build.skillsTab.socketGroupList) do
		if g.enabled ~= false and not g.source and g.gemList and g.gemList[1] then
			build.mainSocketGroup = i
			build.calcsTab.input.skill_number = i
			recalc()
			local o = build.calcsTab.mainOutput
			local d = (o.FullDPS and o.FullDPS > 0 and o.FullDPS) or o.CombinedDPS or o.TotalDPS or 0
			if d == d and d > bestDps then best, bestDps = i, d end
		end
	end
	build.mainSocketGroup = best
	build.calcsTab.input.skill_number = best
	recalc()
	local st = Bridge.state()
	st.characterName = char.name
	st.league = char.league
	return st
end

-- ───────── combat understanding ─────────
local CONFIG_OPTIONS
local function configOptions()
	if not CONFIG_OPTIONS then CONFIG_OPTIONS = LoadModule("Modules/ConfigOptions") end
	return CONFIG_OPTIONS
end
local function asList(x) if type(x) == "table" then return x end return { x } end
local function stripColor(s) return ((s or ""):gsub("%^x%x%x%x%x%x%x", ""):gsub("%^%d", "")) end
local function configInput() return build.configTab.input end

-- PoE2 output names (PoB-PoE2): buildup-based freeze/electrocute, current chill/shock magnitudes, armour break per hit.
local AILMENT_KEYS = { "CurrentChill", "MaximumChill", "FreezeBuildupAvg", "FreezeDurationMod", "CurrentShock", "MaximumShock", "ElectrocuteBuildupAvg",
	"IgniteChance", "IgniteDPS", "BleedChance", "BleedDPS", "PoisonChance", "PoisonDPS", "TotalDot", "ArmourBreakPerHit", "HitChance", "CritChance" }

-- What the main skill does, and which situational options matter for this build (PoB's own relevance logic, as its Config tab uses).
function Bridge.combat()
	local env = build.calcsTab.mainEnv
	local out = build.calcsTab.mainOutput
	local ms = env.player.mainSkill
	local flags = (ms and ms.activeEffect and ms.activeEffect.statSet and ms.activeEffect.statSet.skillFlags) or (ms and ms.skillFlags) or {}
	local relevant = {}
	for _, v in ipairs(configOptions()) do
		if v.var and v.type == "check" then
			local used, sources = false, {}
			local function check(map, names)
				for _, c in ipairs(asList(names)) do
					local mods = map and map[c]
					if mods then
						used = true
						for _, m in ipairs(mods) do
							if #sources < 4 and m.source and m.source ~= "" then sources[#sources + 1] = m.source end
						end
					end
				end
			end
			if v.ifCond then check(env.conditionsUsed, v.ifCond) end
			if v.ifEnemyCond then check(env.enemyConditionsUsed, v.ifEnemyCond) end
			local ifFlag = v.ifPlayerFlag or v.ifFlag
			if ifFlag and ms then
				for _, f in ipairs(asList(ifFlag)) do
					if flags[f] or ms.skillModList:Flag(nil, f) then used = true end
				end
			end
			if used then
				relevant[#relevant + 1] = { var = v.var, label = stripColor(v.label), enemy = (v.ifEnemyCond ~= nil) or (v.var:match("^conditionEnemy") ~= nil), on = configInput()[v.var] == true, sources = sources }
			end
		end
	end
	local types = {}
	for _, t in ipairs({ "Physical", "Fire", "Cold", "Lightning", "Chaos" }) do
		local v = out[t .. "StoredCombinedAvg"]
		if finite(v) then types[t] = v end
	end
	local ail = {}
	for _, k in ipairs(AILMENT_KEYS) do if finite(out[k]) then ail[k] = out[k] end end
	local f = {}
	for _, k in ipairs({ "attack", "spell", "projectile", "melee", "area", "hit", "duration", "totem", "trap", "mine", "minion", "brand" }) do f[k] = flags[k] and true or false end
	return {
		skill = ms and ms.activeEffect and ms.activeEffect.grantedEffect.name or nil,
		flags = f, types = types, ailments = ail, relevant = relevant, stats = pick(out),
		enemyIsBoss = configInput().enemyIsBoss,
	}
end

-- Config changes can set hidden defaults ("placeholders", e.g. boss presets set enemy stats), so snapshot/restore the whole set
-- and let PoB settle with two passes (apply functions run during BuildModList and may change placeholders).
local function activeConfigSet() return build.configTab.configSets[build.configTab.activeConfigSetId] end
local function snapshotConfig()
	local cs = activeConfigSet()
	return { input = copyTable(cs.input), placeholder = copyTable(cs.placeholder or {}), custom = copyTable(cs.customModsList or {}) }
end
local function restoreConfig(s)
	local cs = activeConfigSet()
	wipeTable(cs.input); for k, v in pairs(s.input) do cs.input[k] = v end
	cs.placeholder = cs.placeholder or {}
	wipeTable(cs.placeholder); for k, v in pairs(s.placeholder) do cs.placeholder[k] = v end
	cs.customModsList = copyTable(s.custom)
end
local function settle()
	build.configTab:BuildModList(); recalc()
	build.configTab:BuildModList(); recalc()
end
local function applyValues(values)
	local input = activeConfigSet().input
	for k, v in pairs(values or {}) do if v == false then input[k] = nil else input[k] = v end end
end

-- Stats under several sets of configuration values; the current configuration is restored afterwards.
-- a = { sets = { { name = "...", values = { conditionEnemyFrozen = true, ... } }, ... } }
function Bridge.scenarios(a)
	local snap = snapshotConfig()
	local res = {}
	for _, set in ipairs(a.sets or {}) do
		applyValues(set.values)
		settle()
		res[#res + 1] = { name = set.name, stats = pick(build.calcsTab.mainOutput) }
		restoreConfig(snap)
	end
	settle()
	return { base = pick(build.calcsTab.mainOutput), sets = res }
end

-- Measure stat lines by adding each one as a temporary PoB custom modifier. a = { lines = { "25% increased Cold Damage", ... } }
function Bridge.probeStats(a)
	local snap = snapshotConfig()
	local cs = activeConfigSet()
	settle()
	local res = { base = pick(build.calcsTab.mainOutput), lines = {} }
	for i, line in ipairs(a.lines or {}) do
		cs.customModsList = copyTable(snap.custom)
		table.insert(cs.customModsList, { title = "__probe", enabled = true, text = line })
		build.configTab:BuildModList()
		recalc()
		res.lines[i] = pick(build.calcsTab.mainOutput)
	end
	restoreConfig(snap)
	settle()
	return res
end

-- Dev helper: output keys matching a Lua pattern (for discovering PoB output names).
function Bridge.outputKeys(a)
	local t = {}
	for k, v in pairs(build.calcsTab.mainOutput) do
		if type(k) == "string" and k:match(a.pattern or ".") and (type(v) == "number" or type(v) == "boolean") then t[k] = finite(v) and v or tostring(v) end
	end
	return t
end

-- Stats with each of several skill setups as the main skill (PoB paste format), measured one by one and reverted.
-- a = { texts = { "Permafrost Bolts 9/0  1\nIce Bite II 1/0  1", ... } }
function Bridge.evalGroups(a)
	local st = build.skillsTab
	local prevMain = build.mainSocketGroup
	local out = {}
	for i, text in ipairs(a.texts or {}) do
		local before = #st.socketGroupList
		st:PasteSocketGroup(text)
		if #st.socketGroupList > before then
			local idx = #st.socketGroupList
			build.mainSocketGroup = idx
			build.calcsTab.input.skill_number = idx
			recalc()
			out[i] = pick(build.calcsTab.mainOutput)
			table.remove(st.socketGroupList, idx)
		else
			out[i] = false
		end
	end
	build.mainSocketGroup = prevMain
	build.calcsTab.input.skill_number = prevMain
	recalc()
	return { results = out }
end

-- ───────── passive tree ─────────
local TYPE_CODE = { Notable = "N", Keystone = "K", Mastery = "M", ClassStart = "C", AscendClassStart = "A", Socket = "S" }

-- The whole tree for drawing: positions, kinds, names, stats and connections (from PoB's own tree data).
function Bridge.treeLayout()
	local nodes, edges, seen = {}, {}, {}
	local eo = {}
	for id, node in pairs(build.spec.nodes) do
		if node.x and node.y and node.type ~= "OnlyImage" then
			local sd = {}
			for _, l in ipairs(node.sd or {}) do sd[#sd + 1] = l end
			nodes[#nodes + 1] = {
				id = id, x = math.floor(node.x + 0.5), y = math.floor(node.y + 0.5), t = TYPE_CODE[node.type] or "n",
				a = node.ascendancyName, name = node.dn, sd = sd, attr = node.isAttribute or nil, ic = node.icon,
				-- cluster centre + orbit: links on the same orbit of a cluster are drawn as arcs (like PoB)
				gx = node.group and node.group.x, gy = node.group and node.group.y, o = node.o,
			}
			for _, other in ipairs(node.linked or {}) do
				if other.x and other.type ~= "OnlyImage" then
					local key = id < other.id and (id .. "-" .. other.id) or (other.id .. "-" .. id)
					if not seen[key] then
						seen[key] = true
						-- connection.orbit (PoE2 tree data): non-zero = arc of that orbit's radius; sign = side
						local orb = 0
						for _, cn in pairs(node.connections or {}) do if cn.id == other.id then orb = cn.orbit or 0 end end
						if orb == 0 then for _, cn in pairs(other.connections or {}) do if cn.id == id then orb = -(cn.orbit or 0) end end end
						edges[#edges + 1] = { id, other.id }
						eo[#eo + 1] = orb
					end
				end
			end
		end
	end
	return { version = build.spec.treeVersion, nodes = nodes, edges = edges, eo = eo, radii = build.spec.tree.orbitRadii }
end

-- Every unallocated notable/keystone within maxDist points of your tree, valued with its whole path (PoB calculation).
function Bridge.nearbyNotables(a)
	local maxDist = a.maxDist or 6
	local calcFunc, baseOut = build.calcsTab:GetMiscCalculator()
	local list = {}
	for id, node in pairs(build.spec.nodes) do
		if not build.spec.allocNodes[id] and (node.type == "Notable" or node.type == "Keystone") and not node.ascendancyName
			and node.pathDist and node.pathDist > 0 and node.pathDist <= maxDist and node.path and #node.path > 0 then
			list[#list + 1] = node
		end
	end
	table.sort(list, function(x, y) return x.pathDist < y.pathDist end)
	local out = {}
	for i = 1, math.min(#list, a.limit or 40) do
		local node = list[i]
		local set, ids = {}, {}
		for _, pn in ipairs(node.path) do set[pn] = true; ids[#ids + 1] = pn.id end
		local sd = {}
		for _, l in ipairs(node.sd or {}) do sd[#sd + 1] = l end
		out[#out + 1] = { id = node.id, name = node.dn, type = node.type, pathLen = #node.path, pathIds = ids, stats = sd, pathStats = pick(calcFunc({ addNodes = set })) }
	end
	return { base = pick(baseOut), notables = out }
end

-- Allocated passives that are not in the build: refundable branches (with what you'd lose) vs connectors you need.
-- Uses PoB's node.depends (the passives that would be deallocated together with a node). a = { planIds = { ... } }
function Bridge.refundCandidates(a)
	local inPlan = {}
	for _, id in ipairs(a.planIds or {}) do inPlan[tonumber(id)] = true end
	local calcFunc, baseOut = build.calcsTab:GetMiscCalculator()
	local out = {}
	for id, node in pairs(build.spec.allocNodes) do
		if not inPlan[id] and node.type ~= "ClassStart" and node.type ~= "AscendClassStart" then
			local branch, keeps = {}, {}
			for _, dep in ipairs(node.depends or { node }) do
				if inPlan[dep.id] then keeps[#keeps + 1] = dep else branch[#branch + 1] = dep end
			end
			local entry = { id = id, name = node.dn, type = node.type, ascendancy = node.ascendancyName }
			if #keeps > 0 then
				table.sort(keeps, function(x, y) return (x.type == "Notable" and 0 or 1) < (y.type == "Notable" and 0 or 1) end)
				entry.connector = true
				entry.keeps = {}
				for i = 1, math.min(3, #keeps) do entry.keeps[i] = keeps[i].dn end
			else
				local set, ids = {}, {}
				for _, n in ipairs(branch) do set[n] = true; ids[#ids + 1] = n.id end
				entry.branchIds = ids
				entry.without = pick(calcFunc({ removeNodes = set }))
			end
			out[#out + 1] = entry
		end
	end
	return { base = pick(baseOut), nodes = out }
end

-- Classes and ascendancies known to this PoB version (for building a character without a PoB code).
function Bridge.classes()
	local out = {}
	for name, id in pairs(build.spec.tree.classNameMap) do
		local cls = build.spec.tree.classes[id]
		local asc = {}
		for i, a in pairs(cls.classes or {}) do if i ~= 0 and a.name then asc[#asc + 1] = a.name end end
		table.sort(asc)
		out[#out + 1] = { name = name, ascendancies = asc }
	end
	table.sort(out, function(x, y) return x.name < y.name end)
	return out
end

-- Fresh character: class (+ascendancy), skill groups in PoB's socket-group paste format ("Spark 10/0  1\nLightning Infusion 1/0  1").
function Bridge.newBuild(a)
	newBuild()
	local tree = build.spec.tree
	local classId = tree.classNameMap[a.className or ""]
	if not classId then error("Unknown class: " .. tostring(a.className)) end
	build.spec:SelectClass(classId)
	if a.ascendancy and a.ascendancy ~= "" then
		for id, asc in pairs(tree.classes[classId].classes or {}) do
			if asc.name == a.ascendancy then build.spec:SelectAscendClass(id) end
		end
	end
	for _, group in ipairs(a.skills or {}) do build.skillsTab:PasteSocketGroup(group) end
	build.mainSocketGroup = 1
	build.calcsTab.input.skill_number = 1
	if a.level then build.characterLevel = a.level; build.characterLevelAutoMode = false end
	recalc()
	return Bridge.state()
end

-- Campaign resistance penalty etc. (PoB Configuration tab variables)
function Bridge.setConfig(a)
	applyValues(a.values)
	settle()
	return Bridge.state()
end

function Bridge.exportXML()
	return { xml = build:SaveDB("code") }
end

-- Uniques wearable at a.level (gear only: no jewels, flasks, charms), for the "uniques worth getting" finder.
function Bridge.uniques(a)
	local out = {}
	local skip = { Jewel = true, Flask = true, Charm = true, Relic = true, Tablet = true, Waystone = true, SoulCore = true }
	for ty, list in pairs(data.uniques or {}) do
		if not skip[ty] then
			for _, raw in pairs(list) do
				local ok, item = pcall(function() return new("Item"):Item(raw, "UNIQUE", true) end)
				if ok and item and item.base and item.name then
					local req = (item.requirements and item.requirements.level) or (item.base.req and item.base.req.level) or 0
					if req <= (a.level or 100) then
						out[#out + 1] = { name = item.title or item.name, base = item.baseName or "", type = item.base.type or ty, req = req, raw = raw }
					end
				end
			end
		end
	end
	table.sort(out, function(x, y) return x.req > y.req end)
	return out
end

function Bridge.parseItem(a)
	local item, err = newItem(a.raw)
	if not item then return { error = err } end
	return itemSummary(item)
end

-- Item data for the assistant's item engine (prefix/suffix mods with tiers and weights, gear bases, runes),
-- read from this PoB checkout's own data files. Same shape as data/gamedata.json.
local GEAR_BASE_FILES = { "amulet", "axe", "belt", "body", "boots", "bow", "claw", "crossbow", "dagger", "flail", "focus", "gloves",
	"helmet", "mace", "quiver", "ring", "sceptre", "shield", "spear", "staff", "sword", "talisman", "wand" }
function Bridge.gameData()
	local function lines(t)
		local out = {}
		for _, x in ipairs(t) do if type(x) == "string" then out[#out + 1] = x end end
		return out
	end
	local mods = {}
	for id, m in pairs(LoadModule("Data/ModItem")) do
		if type(m) == "table" and (m.type == "Prefix" or m.type == "Suffix") then
			local x = lines(m)
			if #x > 0 then
				local w = {}
				for i, k in ipairs(m.weightKey or {}) do w[#w + 1] = { k, (m.weightVal or {})[i] or 0 } end
				mods[#mods + 1] = { id = id, t = m.type == "Prefix" and "P" or "S", a = m.affix or "", g = m.group or id, l = m.level or 1, x = x, w = w, tg = m.modTags or {} }
			end
		end
	end
	table.sort(mods, function(p, q) return p.id < q.id end)
	local bases = {}
	for _, f in ipairs(GEAR_BASE_FILES) do
		local tbl = {}
		LoadModule("Data/Bases/" .. f)(tbl)
		local names = {}
		for k in pairs(tbl) do names[#names + 1] = k end
		table.sort(names)
		for _, k in ipairs(names) do
			local b = tbl[k]
			if type(b) == "table" and b.name and not b.hidden then
				local tags = {}
				for t, on in pairs(b.tags or {}) do if on then tags[#tags + 1] = t end end
				table.sort(tags)
				local req = b.req or {}
				bases[#bases + 1] = {
					n = b.name, ty = b.type, st = b.subType or "", tags = tags, imp = b.implicit or "", sk = b.socketLimit or 0,
					req = { l = req.level or 1, s = req.str or 0, d = req.dex or 0, i = req.int or 0 },
					ar = b.armour and { a = b.armour.Armour or 0, e = b.armour.Evasion or 0, es = b.armour.EnergyShield or 0, bl = b.armour.BlockChance or 0 } or nil,
					wp = b.weapon and { mn = b.weapon.PhysicalMin or 0, mx = b.weapon.PhysicalMax or 0, cr = b.weapon.CritChanceBase or 0, aps = b.weapon.AttackRateBase or 0 } or nil,
					sp = b.spirit or 0,
				}
			end
		end
	end
	local runes = {}
	local runeNames = {}
	local runeTable = LoadModule("Data/ModRunes")
	for name in pairs(runeTable) do runeNames[#runeNames + 1] = name end
	table.sort(runeNames)
	for _, name in ipairs(runeNames) do
		for slot, r in pairs(runeTable[name]) do
			if type(r) == "table" then
				local x = lines(r)
				if #x > 0 then runes[#runes + 1] = { n = name, slot = slot, ty = r.type or "", x = x, l = r.levelReq or 1 } end
			end
		end
	end
	return { mods = mods, bases = bases, runes = runes }
end

-- Game data the app needs besides items: gold cost of a passive refund by character level, and every charm and
-- flask base (what it does, when it triggers, the level it needs).
function Bridge.misc()
	local utility = {}
	for _, b in pairs(data.itemBases) do
		if b.type == "Charm" or b.type == "Flask" then
			utility[#utility + 1] = {
				name = b.name, type = b.type, sub = b.subType, implicit = b.implicit, req = b.req and b.req.level or 1,
				buff = b.charm and b.charm.buff or (b.flask and b.flask.buff) or nil,
				duration = (b.charm and b.charm.duration) or (b.flask and b.flask.duration) or nil,
				life = b.flask and b.flask.life or nil, mana = b.flask and b.flask.mana or nil,
			}
		end
	end
	table.sort(utility, function(x, y) return x.req < y.req end)
	return { respec = data.goldRespecPrices, utility = utility }
end

-- Hypotheticals, each measured on its own against the loaded character, which is left unchanged.
-- a = { cases = { { add = {nodeIds}, remove = {nodeIds}, items = { [slot] = rawText | "" (empty slot) }, group = "PoB skill group text" }, ... } }
-- Everything in one case applies together. `group` replaces the main skill's group. Returns { base = stats, results = { stats | false } }.
function Bridge.whatIf(a)
	local itemsTab, st = build.itemsTab, build.skillsTab
	local base = pick((select(2, build.calcsTab:GetMiscCalculator())))
	local out = {}
	for i, case in ipairs(a.cases or {}) do
		local undo = {}
		local ok, res = pcall(function()
			for slotName, raw in pairs(case.items or {}) do
				local slot = itemsTab.slots[slotName]
				local prev = slot.selItemId
				local id = 0
				if raw ~= "" then
					local item, err = newItem(raw)
					if not item then error(err) end
					itemsTab:AddItem(item, true)
					id = item.id
				end
				undo[#undo + 1] = function()
					slot:SetSelItemId(prev)
					if id ~= 0 then itemsTab:DeleteItem(itemsTab.items[id], true) end
				end
				slot:SetSelItemId(id)
			end
			if case.group then
				local prevMain, before = build.mainSocketGroup, #st.socketGroupList
				st:PasteSocketGroup(case.group)
				if #st.socketGroupList == before then error("skill group not accepted") end
				build.mainSocketGroup = #st.socketGroupList
				undo[#undo + 1] = function()
					table.remove(st.socketGroupList)
					build.mainSocketGroup = prevMain
				end
			end
			local add, remove = {}, {}
			for _, id in ipairs(case.add or {}) do local n = build.spec.nodes[id]; if n then add[n] = true end end
			for _, id in ipairs(case.remove or {}) do local n = build.spec.allocNodes[id]; if n then remove[n] = true end end
			local calcFunc = build.calcsTab:GetMiscCalculator()
			return pick(calcFunc({ addNodes = next(add) and add or nil, removeNodes = next(remove) and remove or nil }))
		end)
		for j = #undo, 1, -1 do undo[j]() end
		out[i] = ok and res or false
	end
	return { base = base, results = out }
end

-- ───────── the brain: joint hypotheticals, reachable passives, legal supports ─────────

-- A copy of socket group `old` holding the gems written in `text` (PoB paste format). Gems the group already has keep their
-- own settings (chosen stat set, minion, corruption…), only level and quality change.
local function regroup(old, text)
	local g = copyTable(old, true)
	g.gemList = {}
	local used = {}
	for line in text:gmatch("[^\r\n]+") do
		local name, level, quality = line:match("^%s*(.-)%s+(%d+)/(%d+)")
		if name and name ~= "" then
			local gi
			for _, x in ipairs(old.gemList) do
				if x.nameSpec == name and not used[x] then used[x] = true; gi = copyTable(x, true); break end
			end
			gi = gi or { nameSpec = name, enabled = true, count = 1, enableGlobal1 = true, enableGlobal2 = true, corrupted = false, corruptLevel = 0 }
			gi.level, gi.quality = tonumber(level), tonumber(quality)
			g.gemList[#g.gemList + 1] = gi
		end
	end
	build.skillsTab:ProcessSocketGroup(g)
	local active = false
	for _, gi in ipairs(g.gemList) do
		local ge = gi.gemData and gi.gemData.grantedEffect or gi.grantedEffect
		if not ge then error("no gem called " .. tostring(gi.nameSpec)) end
		-- PoB counts support gems for the attribute requirement (+5 each) from this field, which only its main pass sets
		if ge.support then gi.supportEffect = { grantedEffect = ge } else active = true end
	end
	if not active then error("no skill gem in the group") end
	return g
end

-- An attribute passive with the attribute already chosen (unallocated ones have no stats yet). which = "Strength" | "Dexterity" | "Intelligence"
local function withAttribute(node, which)
	local tn = build.spec.tree.nodes[node.id]
	for _, option in ipairs(tn and tn.options or {}) do
		if option.dn == which then
			local n = copyTableSafe(tn, true, true) -- as PassiveSpec:SwitchAttributeNode does
			build.spec:ReplaceNode(n, option)
			build.spec.tree:ProcessStats(n)
			n.allocMode = node.allocMode or 0
			return n
		end
	end
	return node
end

-- Hypotheticals, each measured on its own on top of `common`; the loaded character is left unchanged.
-- a = { common = case | nil, cases = { case, ... } }
-- case = { add = {ids}, remove = {ids}, attr = { [id] = "Strength" | "Dexterity" | "Intelligence" }, items = { [slot] = rawText | "" },
--          group = text (replaces the main skill's gems), groups = { [group index] = text } }
-- Returns { base = stats now, results = { stats | false, ... }, errors = { [case] = text } }.
function Bridge.evalPlan(a)
	local itemsTab, st, spec = build.itemsTab, build.skillsTab, build.spec
	local calcFunc, baseOut = build.calcsTab:GetMiscCalculator()
	local base = pick(baseOut)
	local flag = build.buildFlag
	local made, attrs = {}, {} -- items and attribute passives are built once per call
	local function item(slotName, raw)
		local key = slotName .. "\n" .. raw
		if not made[key] then
			local it, err = newItem(raw)
			if not it then error(err) end
			itemsTab:AddItem(it, true)
			made[key] = it
		end
		return made[key].id
	end
	local function apply(case, undo)
		for slotName, raw in pairs(case.items or {}) do
			local slot = itemsTab.slots[slotName]
			if not slot then error("no slot " .. tostring(slotName)) end
			local prev = slot.selItemId
			local id = raw ~= "" and item(slotName, raw) or 0
			undo[#undo + 1] = function() slot:SetSelItemId(prev) end
			slot:SetSelItemId(id)
		end
		local groups = {}
		for i, text in pairs(case.groups or {}) do groups[tonumber(i)] = text end
		if case.group then groups[build.mainSocketGroup] = case.group end
		for i, text in pairs(groups) do
			local old = st.socketGroupList[i]
			if not old then error("no skill group " .. i) end
			local new = regroup(old, text)
			undo[#undo + 1] = function() st.socketGroupList[i] = old end
			st.socketGroupList[i] = new
		end
	end
	local function nodes(case, add, remove)
		local attr = case.attr or {}
		for _, id in ipairs(case.add or {}) do
			local n = spec.nodes[id]
			if n and not spec.allocNodes[id] then
				local which = attr[tostring(id)]
				if n.isAttribute and which then
					local key = id .. which
					attrs[key] = attrs[key] or withAttribute(n, which)
					n = attrs[key]
				end
				add[n] = true
			end
		end
		for _, id in ipairs(case.remove or {}) do
			local n = spec.allocNodes[id]
			if n then remove[n] = true end
		end
	end
	local function rollback(undo) for j = #undo, 1, -1 do undo[j]() end end

	local out, errors, common = {}, {}, a.common or {}
	local cundo = {}
	local ok, err = pcall(apply, common, cundo)
	if ok then
		for i, case in ipairs(a.cases or {}) do
			local undo = {}
			local ok2, res = pcall(function()
				apply(case, undo)
				local add, remove = {}, {}
				nodes(common, add, remove)
				nodes(case, add, remove)
				return pick(calcFunc({ addNodes = next(add) and add or nil, removeNodes = next(remove) and remove or nil }))
			end)
			rollback(undo)
			out[i] = ok2 and res or false
			if not ok2 then errors[tostring(i)] = tostring(res) end
		end
	end
	rollback(cundo)
	for _, it in pairs(made) do itemsTab:DeleteItem(it, true) end
	build.buildFlag = flag
	if not ok then error(err) end
	return { base = base, results = out, errors = next(errors) and errors or nil }
end

-- The part of the passive tree the character can reach within `maxDist` points, plus what is allocated (for connectivity).
-- Left out: ascendancy passives, campaign reward passives, passives whose unlock condition isn't met.
function Bridge.treeReach(a)
	local spec, maxDist = build.spec, a.maxDist or 8
	local function usable(n)
		if n.ascendancyName or n.type == "OnlyImage" or n.type == "Mastery" or n.type == "AscendClassStart" then return false end
		if n.alloc then return true end
		return not n.isQuestReward and n.type ~= "ClassStart" and n.path and n.pathDist and n.pathDist > 0 and n.pathDist <= maxDist
			and not n.isOnlyWeaponSet and not n.isMultipleChoiceOption
	end
	local out = {}
	for id, n in pairs(spec.nodes) do
		if usable(n) then
			local links, sd = {}, {}
			for _, o in ipairs(n.linked or {}) do if usable(o) then links[#links + 1] = o.id end end
			for _, l in ipairs(n.sd or {}) do sd[#sd + 1] = l end
			out[#out + 1] = {
				id = id, name = n.dn, type = n.type, links = links, sd = sd, attr = n.isAttribute and true or false, alloc = n.alloc and true or false,
				free = (n.isQuestReward or n.isFreeAllocate) and true or false, set = n.allocMode or 0,
				dist = n.pathDist or 0, partial = (n.unknown or n.extra) and true or false,
			}
		end
	end
	return { nodes = out }
end

-- Supports the main skill (or group a.group) can use, with what they say and what PoB can't calculate about them.
-- `tier` is the uncut support gem level they are cut from (0 = not cut from uncut gems: old or drop-only).
function Bridge.supportCandidates(a)
	local group = build.skillsTab.socketGroupList[a.group or build.mainSocketGroup]
	local active
	for _, s in ipairs(build.calcsTab.mainEnv.player.activeSkillList) do
		if s.socketGroup == group and not (s.activeEffect.srcInstance and s.activeEffect.srcInstance.fromItem) then active = s; break end
	end
	active = active or build.calcsTab.mainEnv.player.mainSkill
	local ATTR = { "Str", "Dex", "Int" }
	local out = {}
	for _, g in pairs(data.gems) do
		local ge = g.grantedEffect
		if ge.support and not ge.fromItem and not ge.fromTree and not ge.legacy and not ge.hidden and calcLib.canGrantedEffectSupportActiveSkill(ge, active) then
			local lv = ge.levels[1] or {}
			local lines, unknown = {}, {}
			for _, set in ipairs(ge.statSets or {}) do
				pcall(function()
					local stats = calcLib.buildSkillInstanceStats({ level = 1, quality = 0 }, ge, set)
					local text, map = data.describeStats(stats, set.statDescriptionScope)
					for _, l in ipairs(text) do
						local stat = map[l]
						lines[#lines + 1] = stripColor(l)
						if stat and not ((set.statMap and set.statMap[stat]) or data.skillStatMap[stat]) then unknown[#unknown + 1] = stripColor(l) end
					end
				end)
			end
			local fam = {}
			for _, f in ipairs(ge.gemFamily or {}) do fam[#fam + 1] = f end
			out[#out + 1] = {
				name = g.name, tier = g.Tier or 0, lineage = ge.isLineage and true or false, attr = ATTR[ge.color or 0], family = fam,
				reqLevel = lv.levelRequirement or 0, cost = lv.manaMultiplier or 0, spirit = lv.spiritReservationFlat or 0,
				text = stripColor(ge.description), lines = lines, unknown = unknown,
			}
		end
	end
	table.sort(out, function(x, y) return x.name < y.name end)
	return { skill = active.activeEffect.grantedEffect.name, supports = out }
end

-- Entry point used by the host: Bridge.call(name, jsonArgs) -> json
function Bridge.call(name, json)
	local args = dkjson.decode(json) or {}
	local fn = Bridge[name]
	if not fn then return dkjson.encode({ ok = false, error = "unknown function " .. tostring(name) }) end
	local ok, res = pcall(fn, args)
	if not ok then return dkjson.encode({ ok = false, error = tostring(res) }) end
	return dkjson.encode({ ok = true, result = res })
end

return "bridge ready"
