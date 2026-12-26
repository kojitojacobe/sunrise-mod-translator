//! Armor Glance's key binding, config-screen extension point and screen interaction through the
//! compat bridge Starling drives: registration data, factory bridge, Screen/Button/Slider input,
//! and Escape save/close.
use sunrise_compat::host::{GuiDraw, Host, MemoryHost};
use sunrise_compat::screens::{current, input, render, set_screen, tick, Input};
use sunrise_compat::{api, glue, neo, Rt, V};
use std::collections::HashMap;

const KEY_INIT: &str = "net/minecraft/client/KeyMapping.<init>.(Ljava/lang/String;ILjava/lang/String;)V";
const KEY_IS_DOWN: &str = "net/minecraft/client/KeyMapping.isDown.()Z";
const KEY_CONSUME: &str = "net/minecraft/client/KeyMapping.consumeClick.()Z";
const REGISTER_EVENT: &str = "net/neoforged/neoforge/client/event/RegisterKeyMappingsEvent";
const REGISTER_KEY: &str =
    "net/neoforged/neoforge/client/event/RegisterKeyMappingsEvent.register.(Lnet/minecraft/client/KeyMapping;)V";
const COMPONENT_LITERAL: &str =
    "net/minecraft/network/chat/Component.literal.(Ljava/lang/String;)Lnet/minecraft/network/chat/MutableComponent;";
const EMPTY: &str =
    "net/minecraft/network/chat/Component.empty.()Lnet/minecraft/network/chat/MutableComponent;";
const SCREEN_INIT: &str =
    "net/minecraft/client/gui/screens/Screen.<init>.(Lnet/minecraft/network/chat/Component;)V";
const MC_SET_SCREEN: &str =
    "net/minecraft/client/Minecraft.setScreen.(Lnet/minecraft/client/gui/screens/Screen;)V";
const MC_GET_INSTANCE: &str =
    "net/minecraft/client/Minecraft.getInstance.()Lnet/minecraft/client/Minecraft;";
const ADD_WIDGET: &str =
    "net/minecraft/client/gui/screens/Screen.addRenderableWidget.(Lnet/minecraft/client/gui/components/events/GuiEventListener;)Lnet/minecraft/client/gui/components/events/GuiEventListener;";
const BUTTON_BUILDER: &str =
    "net/minecraft/client/gui/components/Button.builder.(Lnet/minecraft/network/chat/Component;Lnet/minecraft/client/gui/components/Button$OnPress;)Lnet/minecraft/client/gui/components/Button$Builder;";
const BUTTON_BOUNDS: &str =
    "net/minecraft/client/gui/components/Button$Builder.bounds.(IIII)Lnet/minecraft/client/gui/components/Button$Builder;";
const BUTTON_BUILD: &str =
    "net/minecraft/client/gui/components/Button$Builder.build.()Lnet/minecraft/client/gui/components/Button;";
const SCREEN_RENDER: &str =
    "net/minecraft/client/gui/screens/Screen.render.(Lnet/minecraft/client/gui/GuiGraphics;IIF)V";
const SLIDER_CLASS: &str = "net/minecraft/client/gui/components/AbstractSliderButton";
const SLIDER_INIT: &str =
    "net/minecraft/client/gui/components/AbstractSliderButton.<init>.(IIIILnet/minecraft/network/chat/Component;D)V";
const SLIDER_GET: &str = "net/minecraft/client/gui/components/AbstractSliderButton.getValue.()D";
const SLIDER_UPDATE: &str =
    "net/minecraft/client/gui/components/AbstractSliderButton.updateMessage.()V";

const SCREEN_CLASS: &str = "test/ConfigScreen";
const SLIDER_TEST_CLASS: &str = "test/IntSlider";
const EXTENSION_CLASS: &str = "net/neoforged/neoforge/client/gui/IConfigScreenFactory";
const EXTENSION_POINT: &str =
    "net/neoforged/fml/ModContainer.registerExtensionPoint.(Ljava/lang/Class;Lnet/neoforged/fml/IExtensionPoint;)V";

fn component_literal(rt: &mut Rt, text: &str) -> V {
    let s = rt.string(text);
    api::call(rt, COMPONENT_LITERAL, &[s])
}

fn empty_component(rt: &mut Rt) -> V {
    api::call(rt, EMPTY, &[])
}

/// A fake screen with a button (onPress lambda 50) and an Armor-Glance-style slider subclass
/// (applyValue/updateMessage overridden through `vcall`). Its onClose records the save and calls
/// `setScreen(parent)` as Armor Glance's screen does.
fn fake_screen(rt: &mut Rt) -> V {
    rt.supers.insert(SCREEN_CLASS, "net/minecraft/client/gui/screens/Screen");
    rt.supers.insert(SLIDER_TEST_CLASS, SLIDER_CLASS);
    let s = rt.new_object(SCREEN_CLASS);
    let title = rt.string("Armor Glance");
    let title = api::call(rt, COMPONENT_LITERAL, &[title]);
    api::call(rt, SCREEN_INIT, &[s, title]);
    rt.put_field(s, "parent", V::NULL);
    s
}

fn fake_vcall(rt: &mut Rt, owner_key: &'static str, key: &'static str, args: &[V]) -> V {
    let this = args[0];
    match rt.class_of(this) {
        SCREEN_CLASS => match key {
            "init.()V" => {
                let n = rt.get_field(this, "inits").i();
                rt.put_field(this, "inits", V::I(n + 1));
                let message = component_literal(rt, "Toggle");
                let on_press = rt.lambda_id("net/minecraft/client/gui/components/Button$OnPress", 50, vec![]);
                rt.lambda_info.insert(on_press.r(), ("net/minecraft/client/gui/components/Button$OnPress", "onPress"));
                let builder = api::call(rt, BUTTON_BUILDER, &[message, on_press]);
                let builder = api::call(rt, BUTTON_BOUNDS, &[builder, V::I(10), V::I(10), V::I(100), V::I(20)]);
                let button = api::call(rt, BUTTON_BUILD, &[builder]);
                api::call(rt, ADD_WIDGET, &[this, button]);

                let empty = empty_component(rt);
                let slider = rt.new_object(SLIDER_TEST_CLASS);
                api::call(rt, SLIDER_INIT, &[slider, V::I(10), V::I(40), V::I(100), V::I(20), empty, V::D(0.25)]);
                rt.call_functional(SLIDER_UPDATE, slider, &[]);
                api::call(rt, ADD_WIDGET, &[this, slider]);
                V::Void
            }
            "onClose.()V" => {
                rt.put_field(this, "closed", V::I(1));
                let mc = api::call(rt, MC_GET_INSTANCE, &[]);
                let parent = rt.get_field(this, "parent");
                api::call(rt, MC_SET_SCREEN, &[mc, parent]);
                V::Void
            }
            "render.(Lnet/minecraft/client/gui/GuiGraphics;IIF)V" => {
                let r = api::call(rt, SCREEN_RENDER, args);
                r
            }
            _ => api::call(rt, owner_key, args),
        },
        SLIDER_TEST_CLASS => match key {
            "updateMessage.()V" => {
                let n = rt.get_field(this, "updates").i();
                rt.put_field(this, "updates", V::I(n + 1));
                V::Void
            }
            "applyValue.()V" => {
                let n = rt.get_field(this, "applied").i();
                rt.put_field(this, "applied", V::I(n + 1));
                let value = api::call(rt, SLIDER_GET, &[this]);
                rt.put_field(this, "last", value);
                V::Void
            }
            _ => api::call(rt, owner_key, args),
        },
        _ => api::call(rt, owner_key, args),
    }
}

fn fake_lambdas(rt: &mut Rt, id: u32, _args: &[V]) -> Option<V> {
    match id {
        50 => {
            let n = rt.interned.get("test:presses").copied().unwrap_or(V::I(0)).i();
            rt.interned.insert("test:presses".into(), V::I(n + 1));
            Some(V::Void)
        }
        42 => Some(rt.interned["test:config-screen"]),
        _ => None,
    }
}

/// A host where a mod mapping's held state and clicks come from Starling's mod key mapping handle
/// (`Host::mod_key_down`, `Host::mod_key_click`) instead of the local press counter.
struct KeyHost {
    down: HashMap<String, bool>,
    click: HashMap<String, bool>,
}

impl Host for KeyHost {
    fn block_state(&self, _pos: [i32; 3]) -> String {
        "minecraft:air".into()
    }
    fn set_block_state(&mut self, _pos: [i32; 3], _state: &str) -> bool {
        false
    }
    fn mod_key_down(&self, name: &str) -> Option<bool> {
        self.down.get(name).copied()
    }
    fn mod_key_click(&mut self, name: &str) -> Option<bool> {
        self.click.insert(name.to_owned(), false)
    }
}

#[test]
fn register_key_mappings_event_yields_starling_key_declarations_and_own_clicks_route_to_host() {
    let mut rt = Rt::new();
    sunrise_compat::install();
    rt.lambda_call = Some(fake_lambdas);
    let k = rt.new_object("net/minecraft/client/KeyMapping");
    let name = rt.string("key.armor_glance.settings");
    let category = rt.string("key.categories.misc");
    api::call(&mut rt, KEY_INIT, &[k, name, V::I(59), category]);
    let listener = rt.lambda_id("java/util/function/Consumer", 1, vec![]);
    rt.listeners.push((REGISTER_EVENT.to_owned(), listener));
    let list = sunrise_compat::jutil::new_list(&mut rt, vec![k]);
    rt.interned.insert("test:mappings".into(), list);

    let old = rt.lambda_call;
    rt.lambda_call = Some(|rt: &mut Rt, id: u32, args: &[V]| -> Option<V> {
        if id == 1 {
            let list = rt.interned["test:mappings"];
            for k in sunrise_compat::jutil::elements(rt, list) {
                api::call(rt, REGISTER_KEY, &[args[1], k]);
            }
            return Some(V::Void);
        }
        fake_lambdas(rt, id, args)
    });
    let keys = glue::key_declarations(&mut rt);
    assert_eq!(keys.len(), 1, "one registered mapping");
    let spec = &keys[0];
    assert_eq!(spec.id, "key.armor_glance.settings");
    assert_eq!(spec.label, "key.armor_glance.settings");
    assert_eq!(spec.key, "key.keyboard.semicolon");
    assert_eq!(spec.category, "key.categories.misc");
    assert_eq!(spec.modifiers, 0);
    assert_eq!(spec.context, 0, "universal context");
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);

    // Closures go back to the old mock after the declaration check.
    rt.lambda_call = old;

    let mut h = KeyHost {
        down: HashMap::from([("key.armor_glance.settings".to_owned(), true)]),
        click: HashMap::from([("key.armor_glance.settings".to_owned(), true)]),
    };
    rt.with_host(&mut h, |rt| {
        assert_eq!(api::call(rt, KEY_IS_DOWN, &[k]), V::I(1));
        assert_eq!(api::call(rt, KEY_CONSUME, &[k]), V::I(1));
        assert_eq!(api::call(rt, KEY_CONSUME, &[k]), V::I(0), "consumed once");
    });
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);
}

#[test]
fn config_screen_extension_point_is_captured_and_the_factory_presents_its_screen() {
    let mut rt = Rt::new();
    sunrise_compat::install();
    rt.lambda_call = Some(fake_lambdas);
    rt.mods = vec!["armor_glance".into()];
    rt.vcall = Some(fake_vcall);
    let container = neo::constructor_arg(&mut rt, "net/neoforged/fml/ModContainer");
    let factory = rt.lambda_id(EXTENSION_CLASS, 42, vec![]);
    rt.lambda_info.insert(factory.r(), (EXTENSION_CLASS, "createScreen"));
    let class = rt.class_literal(EXTENSION_CLASS);
    api::call(&mut rt, EXTENSION_POINT, &[container, class, factory]);
    assert!(glue::config_screen_available(&mut rt, "armor_glance"));
    assert!(!glue::config_screen_available(&mut rt, "other_mod"));

    let screen = fake_screen(&mut rt);
    rt.interned.insert("test:config-screen".into(), screen);
    let mut host = MemoryHost { client: true, gui: [427, 240], ..Default::default() };
    host.lang.insert("key.armor_glance.settings".into(), "Open Armor Glance Settings".into());
    let opened = glue::prepare_config_screen(&mut rt, &mut host, "armor_glance");
    assert!(opened, "factory created and presented its screen");
    assert_eq!(current(&rt), screen);
    assert_eq!(rt.get_field(screen, "width"), V::I(427));
    assert_eq!(rt.get_field(screen, "height"), V::I(240));
    let mc = api::call(&mut rt, MC_GET_INSTANCE, &[]);
    assert_eq!(rt.get_field(mc, "screen"), screen);
    // Starling then opens its mod screen; the init-post hook keeps the size and doesn't re-init.
    host.screen = true;
    glue::screen_init_post(&mut rt, &mut host);
    assert_eq!(rt.get_field(screen, "inits"), V::I(1));
    // Starling closing its mod screen itself lets the compat screen go.
    glue::screen_closing(&mut rt, &mut host);
    assert_eq!(current(&rt), V::NULL);
    let mc = api::call(&mut rt, MC_GET_INSTANCE, &[]);
    assert_eq!(rt.get_field(mc, "screen"), V::NULL);
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);
}

#[test]
fn screen_input_renders_clicks_button_drags_slider_and_escape_saves_and_closes() {
    let mut rt = Rt::new();
    sunrise_compat::install();
    rt.lambda_call = Some(fake_lambdas);
    rt.vcall = Some(fake_vcall);
    let s = fake_screen(&mut rt);
    let mut h = MemoryHost { client: true, gui: [427, 240], ..Default::default() };
    rt.with_host(&mut h, |rt| set_screen(rt, s));
    assert!(h.screen);
    assert_eq!(rt.get_field(s, "inits"), V::I(1));
    let slider = rt.get_field(s, "renderables");
    let widgets = sunrise_compat::jutil::elements(&rt, slider);
    assert_eq!(widgets.len(), 2, "button and slider added in init");

    h.drawn_gui.clear();
    h.read_only = true;
    rt.with_host(&mut h, |rt| render(rt, [0.0, 0.0], 0.0));
    let blits: Vec<String> = h
        .drawn_gui
        .iter()
        .filter_map(|d| match d {
            GuiDraw::Blit(t, ..) => Some(t.clone()),
            _ => None,
        })
        .collect();
    assert!(blits.iter().any(|t| t.contains("widget/button")), "{blits:?}");
    assert!(blits.iter().any(|t| t.contains("widget/slider")), "{blits:?}");
    assert!(blits.iter().any(|t| t.contains("slider_handle")), "{blits:?}");
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);

    // Click and release the button at its centre: its onPress runs once.
    assert!(rt.with_host(&mut h, |rt| input(rt, [30.0, 15.0], Input::Press(0), 0)));
    assert_eq!(rt.interned.get("test:presses").copied(), Some(V::I(1)));
    rt.with_host(&mut h, |rt| input(rt, [30.0, 15.0], Input::Release(0), 0));

    // Click the slider at its 50% position: 10 + 4 + 0.5*(100-8) = 60.
    assert!(rt.with_host(&mut h, |rt| input(rt, [60.0, 50.0], Input::Press(0), 0)));
    let w = widgets[1];
    assert_eq!(rt.get_field(w, "updates"), V::I(2), "constructor + click updateMessage");
    assert_eq!(rt.get_field(w, "applied"), V::I(1), "value changed from 0.25 to 0.5");
    let applied = match rt.get_field(w, "last") {
        V::D(d) => d,
        other => panic!("no applied value: {other:?}"),
    };
    assert!(applied > 0.45 && applied < 0.55, "{applied}");

    // Drag left to 0: 10 + 4 = 14.
    rt.with_host(&mut h, |rt| input(rt, [14.0, 50.0], Input::Drag(0, [0.0, 0.0]), 0));
    assert_eq!(rt.get_field(w, "applied"), V::I(2));
    rt.with_host(&mut h, |rt| input(rt, [14.0, 50.0], Input::Release(0), 0));
    let last = match rt.get_field(w, "last") {
        V::D(d) => d,
        other => panic!("no applied value: {other:?}"),
    };
    assert_eq!(last, 0.0);
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);

    // Escape runs onClose (save) and asks the game to close; the close waits for the next tick
    // when the screen only has a read-only host.
    let took = rt.with_host(&mut h, |rt| input(rt, [0.0, 0.0], Input::Key("key.keyboard.escape", true), 0));
    assert!(took);
    assert_eq!(rt.get_field(s, "closed"), V::I(1));
    assert_eq!(current(&rt), V::NULL);
    assert!(h.screen, "close is deferred to the next tick");
    h.read_only = false;
    rt.with_host(&mut h, |rt| tick(rt));
    assert!(!h.screen);
    assert_eq!(rt.get_field(s, "closed"), V::I(1));
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);
}
