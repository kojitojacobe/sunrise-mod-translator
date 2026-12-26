//! What 26.3's NeoForge has that 1.21.1's, which this library follows, has not: a mod for 26.3 calls
//! these. A class that only changed its name is renamed as its jar is read (the translator's
//! `class::renamed`); here is what works another way: the GUI's two-dimensional pose, the HUD as an
//! object of its own, food split into `FoodProperties` and `Consumable`, the debug screen's entries.
use crate::jutil;
use crate::{Rt, V, api};
use serde_json::Value as Json;

/// JOML's stack `GuiGraphics.pose()` gives in 26.3: here the runtime's `PoseStack` itself.
const POSE_2D: &str = "org/joml/Matrix3x2fStack";
const HUD: &str = "net/minecraft/client/gui/Hud";
const GUI: &str = "net/minecraft/client/gui/Gui";
const INPUT: &str = "com/mojang/blaze3d/platform/InputConstants";
const DEBUG_ENTRIES: &str = "net/minecraft/client/gui/components/debug/DebugScreenEntries";
const DEBUG_DISPLAYER: &str = "net/minecraft/client/gui/components/debug/DebugScreenDisplayer";
const PIPELINES: &str = "net/minecraft/client/renderer/RenderPipelines";
const CONSUMABLE: &str = "net/minecraft/world/item/component/Consumable";
const CONSUMABLES: &str = "net/minecraft/world/item/component/Consumables";
const APPLY_EFFECTS: &str = "net/minecraft/world/item/consume_effects/ApplyStatusEffectsConsumeEffect";
const RULES: &str = "net/minecraft/world/level/gamerules/GameRules";
const RULE: &str = "net/minecraft/world/level/gamerules/GameRule";
const TOOLTIP_FACTORIES: &str = "net/neoforged/neoforge/client/event/RegisterClientTooltipComponentFactoriesEvent";
const CONFIG_SCREEN: &str = "net/neoforged/neoforge/client/gui/ConfigurationScreen";
const TOOLTIP_DISPLAY: &str = "net/minecraft/world/item/component/TooltipDisplay";

/// The components' ids [`default_component`] answers.
const FOOD_ID: &str = "minecraft:food";
const CONSUMABLE_ID: &str = "minecraft:consumable";

pub(crate) fn claims(owner: &str, name: &str, desc: &str) -> bool {
    matches!(owner, POSE_2D | HUD | DEBUG_ENTRIES | DEBUG_DISPLAYER | CONSUMABLE | APPLY_EFFECTS | TOOLTIP_DISPLAY)
        || (owner == GUI && matches!(name, "screen" | "$leftHeight" | "$rightHeight"))
        || (owner == INPUT && name == "isKeyDown")
        || (name == "get" && desc.starts_with("(Lnet/minecraft/world/level/gamerules/GameRule;)"))
        || (owner == TOOLTIP_FACTORIES && name == "register")
        || (owner == CONFIG_SCREEN && name == "<init>")
        || matches!(name, "canEat" | "showVehicleHealth")
}

pub fn call(rt: &mut Rt, key: &'static str, args: &[V]) -> Option<V> {
    let (owner, name, desc) = crate::parts(key)?;
    let a = |i: usize| args.get(i).copied().unwrap_or_default();
    let this = a(0);
    Some(match (owner, name) {
        (POSE_2D, "pushMatrix") => {
            api::call(rt, "com/mojang/blaze3d/vertex/PoseStack.pushPose.()V", &[this]);
            this
        }
        (POSE_2D, "popMatrix") => {
            api::call(rt, "com/mojang/blaze3d/vertex/PoseStack.popPose.()V", &[this]);
            this
        }
        (POSE_2D, "translate") if desc.starts_with("(FF)") => {
            api::call(rt, "com/mojang/blaze3d/vertex/PoseStack.translate.(FFF)V", &[this, a(1), a(2), V::F(0.0)]);
            this
        }
        (POSE_2D, "scale") if desc.starts_with("(F)") || desc.starts_with("(FF)") => {
            let y = if desc.starts_with("(FF)") { a(2) } else { a(1) };
            api::call(rt, "com/mojang/blaze3d/vertex/PoseStack.scale.(FFF)V", &[this, a(1), y, V::F(1.0)]);
            this
        }
        (HUD, "getGuiTicks") => V::I(rt.host().map_or(0, |h| h.game_time()) as i32),
        (HUD, "isHidden") => V::I(i32::from(rt.host().is_some_and(|h| h.hud_hidden()))),
        // `Gui` holds the open screen in 26.3, `Minecraft` in 1.21.1.
        (GUI, "screen") => {
            let mc = api::call(rt, "net/minecraft/client/Minecraft.getInstance.()Lnet/minecraft/client/Minecraft;", &[]);
            api::game_field(rt, mc, "screen", "$screen", "net/minecraft/client/Minecraft.$screen.()Lnet/minecraft/client/gui/screens/Screen;")
        }
        // The rows beside the hotbar begin at `Hud.leftHeight`/`rightHeight` in 26.3; 1.21.1's code
        // reads the old static fields off `Gui` (`Gui.$leftHeight`, `Gui.$rightHeight`).
        (GUI, "$leftHeight" | "$rightHeight") if desc == "()I" => {
            let field = if name == "$leftHeight" { "leftHeight" } else { "rightHeight" };
            hud_height(rt, this, field)
        }
        // No key is told of by its GLFW number here: none is down.
        (INPUT, "isKeyDown") if desc == "(I)Z" => V::I(0),
        // The game's debug screen takes no lines from here: an entry registers, and draws nothing.
        (DEBUG_ENTRIES, "register") => a(0),
        (DEBUG_DISPLAYER, _) => V::Void,
        // `Player.canEat(always)`: `invulnerable || always || needsFood()`.
        (_, "canEat") if desc == "(Z)Z" => {
            let hungry = rt.host_mut().is_some_and(|h| {
                h.player_vitals().map_or_else(|| h.player_food(), |v| v.food) < 20 || h.player_creative()
            });
            V::I(i32::from(a(1).i() != 0 || hungry))
        }
        (_, "showVehicleHealth") if desc == "()Z" => {
            V::I(i32::from(rt.instance_of_static(this, "net/minecraft/world/entity/LivingEntity")))
        }
        // A rule is its value: a `Boolean` or an `Integer`.
        (_, "get") if desc.starts_with("(Lnet/minecraft/world/level/gamerules/GameRule;)") => {
            let id = rt.str_of(rt.get_field(a(1), "$id")).unwrap_or("").to_owned();
            let number = rt.get_field(a(1), "$number").i() != 0;
            let default = rt.get_field(a(1), "$default").i();
            let value = rt.host().and_then(|h| h.game_rule(&id)).unwrap_or(default);
            if number { crate::api_common::integer(rt, value) } else { crate::api_common::boolean(rt, value != 0) }
        }
        // A tooltip's own component isn't drawn yet, and there is no screen for a mod's settings.
        (TOOLTIP_FACTORIES, "register") | (CONFIG_SCREEN, "<init>") => V::Void,
        (CONSUMABLE, "onConsumeEffects") => rt.get_field(this, "onConsumeEffects"),
        (APPLY_EFFECTS, "effects") => rt.get_field(this, "effects"),
        (TOOLTIP_DISPLAY, "hideTooltip") => V::I(rt.get_field(this, "hideTooltip").i()),
        _ => return None,
    })
}

pub fn get_static(rt: &mut Rt, owner: &str, field: &str) -> Option<V> {
    match (owner, field) {
        // How the GUI draws is the game's own to choose: a pipeline is its name.
        (PIPELINES, f) if f.starts_with("GUI") => {
            let f = f.to_owned();
            Some(rt.intern(format!("pipeline/{f}"), |rt| {
                let p = rt.new_object("com/mojang/renderpearl/api/pipeline/RenderPipeline");
                let name = rt.string(&f);
                rt.put_field(p, "$name", name);
                p
            }))
        }
        (RULES, f) => {
            let id = f.to_ascii_lowercase();
            let (number, default) = crate::gamerules::declared(&id)?;
            Some(rt.intern(format!("gamerule26/{id}"), |rt| {
                let r = rt.new_object(RULE);
                let name = rt.string(&id);
                rt.put_field(r, "$id", name);
                rt.put_field(r, "$number", V::I(i32::from(number)));
                rt.put_field(r, "$default", V::I(default));
                r
            }))
        }
        (CONSUMABLES, "DEFAULT_FOOD") => Some(rt.intern("consumable/default".into(), |rt| consumable(rt, &Json::Null))),
        (TOOLTIP_DISPLAY, "DEFAULT") => Some(rt.intern("tooltip-display/default".into(), |rt| {
            let d = rt.new_object(TOOLTIP_DISPLAY);
            rt.put_field(d, "hideTooltip", V::I(0));
            d
        })),
        _ => None,
    }
}

/// `Minecraft.gui`'s own part for the HUD (`Gui.hud`): how high the rows beside the hotbar begin.
/// Every layer registered against a row reads it before the game's own row is drawn, or after the
/// game counted it; the game tells of neither, so it stays where the first row is.
pub(crate) fn hud(rt: &mut Rt) -> V {
    rt.intern("compat:hud".into(), |rt| {
        let h = rt.new_object(HUD);
        rt.put_field(h, "leftHeight", V::I(39));
        rt.put_field(h, "rightHeight", V::I(39));
        h
    })
}

/// One row height of the HUD (`leftHeight` or `rightHeight`) as `gui` tells it: its `hud` rows,
/// else the shared rows where the game's own row height is.
fn hud_height(rt: &mut Rt, gui: V, field: &'static str) -> V {
    let rows = rt.get_field(gui, "hud");
    let held = if rows.r() != 0 { rt.get_field(rows, field) } else { V::Void };
    if held != V::Void {
        held
    } else {
        let fallback = hud(rt);
        rt.get_field(fallback, field)
    }
}

/// A default component `id` of the game's item `item` that 26.3's items declare: its food, and how
/// it is consumed. None for another component, and for an item without it.
pub(crate) fn default_component(rt: &mut Rt, item: &str, id: &str) -> Option<V> {
    if !matches!(id, FOOD_ID | CONSUMABLE_ID) {
        return None;
    }
    let kept = format!("default/{item}/{id}");
    if let Some(&v) = rt.interned.get(&kept) {
        return Some(v);
    }
    let json = json_of(&rt.host()?.item_default_component(item, id)?);
    let v = if id == FOOD_ID { crate::food::decode_food(rt, &json).ok()? } else { consumable(rt, &json) };
    rt.interned.insert(kept, v);
    Some(v)
}

/// A `Consumable` as its codec writes one: of its effects, the ones that apply a status effect.
fn consumable(rt: &mut Rt, json: &Json) -> V {
    let mut effects = Vec::new();
    for e in json["on_consume_effects"].as_array().into_iter().flatten() {
        if !matches!(e["type"].as_str(), Some("minecraft:apply_effects" | "apply_effects")) {
            continue;
        }
        let given: Vec<V> = e["effects"].as_array().into_iter().flatten().filter_map(|i| crate::food::decode_effect(rt, i)).collect();
        let apply = rt.new_object(APPLY_EFFECTS);
        let given = jutil::new_list(rt, given);
        rt.put_field(apply, "effects", given);
        effects.push(apply);
    }
    let c = rt.new_object(CONSUMABLE);
    let effects = jutil::new_list(rt, effects);
    rt.put_field(c, "onConsumeEffects", effects);
    c
}

/// A tag as the JSON a codec reads.
fn json_of(tag: &crate::host::Nbt) -> Json {
    use crate::host::Nbt;
    match tag {
        Nbt::Byte(v) => Json::from(*v),
        Nbt::Short(v) => Json::from(*v),
        Nbt::Int(v) => Json::from(*v),
        Nbt::Long(v) => Json::from(*v),
        Nbt::Float(v) => Json::from(*v),
        Nbt::Double(v) => Json::from(*v),
        Nbt::String(v) => Json::from(v.as_str()),
        Nbt::List(l) => l.iter().map(json_of).collect(),
        Nbt::Compound(c) => Json::Object(c.iter().map(|(k, v)| (k.clone(), json_of(v))).collect()),
        Nbt::ByteArray(l) => l.iter().map(|v| Json::from(*v)).collect(),
        Nbt::IntArray(l) => l.iter().map(|v| Json::from(*v)).collect(),
        Nbt::LongArray(l) => l.iter().map(|v| Json::from(*v)).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{MemoryHost, Nbt};
    use std::collections::BTreeMap;

    fn compound(fields: &[(&str, Nbt)]) -> Nbt {
        Nbt::Compound(fields.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect::<BTreeMap<_, _>>())
    }

    /// A game item's food and how it is consumed, as 26.3 keeps them: two components, the effects
    /// with the second. An item with neither gives none.
    #[test]
    fn a_game_items_food_and_effects_are_its_components() {
        let mut rt = Rt::new();
        let mut host = MemoryHost::default();
        let food = compound(&[("nutrition", Nbt::Int(4)), ("saturation", Nbt::Float(0.8))]);
        let hunger = compound(&[("id", Nbt::String("minecraft:hunger".into())), ("duration", Nbt::Int(600))]);
        let apply = compound(&[("type", Nbt::String("minecraft:apply_effects".into())), ("effects", Nbt::List(vec![hunger]))]);
        let other = compound(&[("type", Nbt::String("minecraft:clear_all_effects".into()))]);
        host.item_components.insert(("minecraft:rotten_flesh".into(), FOOD_ID.into()), food);
        host.item_components.insert(
            ("minecraft:rotten_flesh".into(), CONSUMABLE_ID.into()),
            compound(&[("on_consume_effects", Nbt::List(vec![other, apply]))]),
        );
        rt.with_host(&mut host, |rt| {
            let f = default_component(rt, "minecraft:rotten_flesh", FOOD_ID).unwrap();
            assert_eq!((rt.get_field(f, "nutrition"), rt.get_field(f, "saturation")), (V::I(4), V::F(0.8)));
            let c = default_component(rt, "minecraft:rotten_flesh", CONSUMABLE_ID).unwrap();
            let effects = rt.get_field(c, "onConsumeEffects");
            assert!(matches!(&rt.heap[effects.r() as usize].data, crate::Data::List(l) if l.len() == 1));
            assert!(default_component(rt, "minecraft:stone", FOOD_ID).is_none());
        });
    }

    /// 26.3's rules by the game's own names, boxed.
    #[test]
    fn a_game_rule_is_its_value() {
        let mut rt = Rt::new();
        let rule = get_static(&mut rt, RULES, "NATURAL_HEALTH_REGENERATION").unwrap();
        let v = call(&mut rt, "net/minecraft/world/level/gamerules/GameRules.get.(Lnet/minecraft/world/level/gamerules/GameRule;)Ljava/lang/Object;", &[V::NULL, rule]).unwrap();
        assert_eq!((rt.class_of(v), rt.get_field(v, "value")), ("java/lang/Boolean", V::I(1)));
        assert!(get_static(&mut rt, RULES, "NO_SUCH_RULE").is_none());
    }
}
