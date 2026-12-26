//! AppleSkin's last unmapped API methods, as the mod calls them.
use sunrise_compat::host::{EntityView, Host, MemoryHost};
use sunrise_compat::{api, jutil, menus, network, tags, Rt, V};

const GET_UUID: &str =
    "net/minecraft/world/entity/player/Player.getUUID.()Ljava/util/UUID;";
const UUID_EQUALS: &str = "java/util/UUID.equals.(Ljava/lang/Object;)Z";
const GET_VEHICLE: &str =
    "net/minecraft/world/entity/player/Player.getVehicle.()Lnet/minecraft/world/entity/Entity;";
const ENTITY_ID: &str = "net/minecraft/world/entity/Entity.getId.()I";
const HOLDER_VALUE: &str = "net/minecraft/core/Holder.value.()Ljava/lang/Object;";
const HOLDER_DIRECT: &str =
    "net/minecraft/core/Holder.direct.(Ljava/lang/Object;)Lnet/minecraft/core/Holder;";
const WRAP_AS_HOLDER: &str =
    "net/minecraft/core/Registry.wrapAsHolder.(Ljava/lang/Object;)Lnet/minecraft/core/Holder;";
const ITEM_REGISTRY: &str = "net/minecraft/core/registries/BuiltInRegistries.ITEM";
const STONE_ITEM: &str = "net/minecraft/world/item/Items.STONE";
const TYPE_OF: &str =
    "net/minecraft/network/protocol/common/custom/CustomPacketPayload.type.()Lnet/minecraft/network/protocol/common/custom/CustomPacketPayload$Type;";
const PAYLOAD_TYPE_CLASS: &str =
    "net/minecraft/network/protocol/common/custom/CustomPacketPayload$Type";
const TYPE_INIT: &str =
    "net/minecraft/network/protocol/common/custom/CustomPacketPayload$Type.<init>.(Lnet/minecraft/resources/ResourceLocation;)V";
const TYPE_ID: &str = "net/minecraft/network/protocol/common/custom/CustomPacketPayload$Type.id.()Lnet/minecraft/resources/ResourceLocation;";
const RESOURCE_LOCATION: &str =
    "net/minecraft/resources/ResourceLocation.fromNamespaceAndPath.(Ljava/lang/String;Ljava/lang/String;)Lnet/minecraft/resources/ResourceLocation;";
const GET_LEFT: &str =
    "net/neoforged/neoforge/client/event/CustomizeGuiOverlayEvent$DebugText.getLeft.()Ljava/util/List;";
const LIST_ADD: &str = "java/util/List.add.(Ljava/lang/Object;)Z";
const DEBUG_TEXT: &str =
    "net/neoforged/neoforge/client/event/CustomizeGuiOverlayEvent$DebugText";

/// A game whose window plays under one profile.
struct Window {
    profile: Option<u128>,
}

impl Host for Window {
    fn block_state(&self, _pos: [i32; 3]) -> String {
        "minecraft:air".into()
    }
    fn set_block_state(&mut self, _pos: [i32; 3], _state: &str) -> bool {
        false
    }
    fn client_profile(&self) -> Option<(String, u128)> {
        self.profile.map(|id| ("Notch".to_owned(), id))
    }
}

fn uuid_equals(rt: &mut Rt, got: V, id: u128) -> bool {
    assert_ne!(got.r(), 0, "a UUID object");
    let expected = tags::uuid(rt, (id >> 64) as i64, id as i64);
    api::call(rt, UUID_EQUALS, &[got, expected]) == V::I(1)
}

/// A player's own UUID is the host's profile: a server player's from the server's
/// `ServerPlayer`, a client's own from the window's profile.
#[test]
fn player_uuid_is_the_hosts_player_profile() {
    let uuid = 0x0123_4567_89ab_cdef_0011_2233_4455_6677u128;

    let mut rt = Rt::new();
    sunrise_compat::install();
    let mut host = MemoryHost {
        player_id: Some(uuid),
        players: vec![(uuid, [0.5, 64.0, 0.5])],
        ..MemoryHost::default()
    };
    rt.with_host(&mut host, |rt| {
        let player = menus::server_player(rt, uuid);
        let got = api::call(rt, GET_UUID, &[player]);
        assert!(uuid_equals(rt, got, uuid), "the server player's UUID");
        assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);
    });

    let mut rt = Rt::new();
    sunrise_compat::install();
    let mut host = Window { profile: Some(uuid) };
    rt.with_host(&mut host, |rt| {
        let player = network::local_player(rt);
        let got = api::call(rt, GET_UUID, &[player]);
        assert!(uuid_equals(rt, got, uuid), "the window profile's UUID");
        assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);
    });

    // A base player object with no game behind it still gives a UUID (the offline "Player").
    let mut rt = Rt::new();
    sunrise_compat::install();
    let bare = rt.new_object("net/minecraft/world/entity/player/Player");
    let got = api::call(&mut rt, GET_UUID, &[bare]);
    assert_ne!(got.r(), 0);
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);
}

/// `Player.getVehicle()` is the vehicle the host says the player rides (a server player's by
/// UUID, a client player's from its client), and null with none.
#[test]
fn player_vehicle_is_the_hosts_vehicle_or_null() {
    let uuid = 0xabc;
    let vehicle = 42;
    let mut rt = Rt::new();
    sunrise_compat::install();
    let mut host = MemoryHost {
        player_id: Some(uuid),
        players: vec![(uuid, [0.5, 64.0, 0.5])],
        ..MemoryHost::default()
    };
    host.vehicles.insert(uuid, vehicle);
    host.entities.push(EntityView {
        id: vehicle,
        kind: "minecraft:oak_boat".into(),
        pos: [0.5, 64.0, 0.5],
        ..EntityView::default()
    });
    rt.with_host(&mut host, |rt| {
        let player = menus::server_player(rt, uuid);
        let got = api::call(rt, GET_VEHICLE, &[player]);
        assert_ne!(got.r(), 0);
        assert_eq!(api::call(rt, ENTITY_ID, &[got]), V::I(vehicle));
        assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);

        let other = menus::server_player(rt, 0xdef);
        assert_eq!(api::call(rt, GET_VEHICLE, &[other]), V::NULL);
        assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);
    });

    let mut rt = Rt::new();
    sunrise_compat::install();
    let mut host = MemoryHost {
        client: true,
        client_vehicle: Some(vehicle),
        ..MemoryHost::default()
    };
    host.entities.push(EntityView {
        id: vehicle,
        kind: "minecraft:oak_boat".into(),
        pos: [0.5, 64.0, 0.5],
        ..EntityView::default()
    });
    rt.with_host(&mut host, |rt| {
        let player = network::local_player(rt);
        let got = api::call(rt, GET_VEHICLE, &[player]);
        assert_ne!(got.r(), 0);
        assert_eq!(api::call(rt, ENTITY_ID, &[got]), V::I(vehicle));
        assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);
    });

    // A base player object with no vehicle the host tells of rides nothing.
    let mut rt = Rt::new();
    sunrise_compat::install();
    let bare = rt.new_object("net/minecraft/world/entity/player/Player");
    assert_eq!(api::call(&mut rt, GET_VEHICLE, &[bare]), V::NULL);
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);
}

/// `Holder.value()` unwraps a direct or registry holder (its value, or null for an unmatched
/// registry key), and a holder with no value gives null without missing.
#[test]
fn holder_value_unwraps_direct_and_registry_holders() {
    let mut rt = Rt::new();
    sunrise_compat::install();
    let text = rt.string("held");
    let direct = api::call(&mut rt, HOLDER_DIRECT, &[text]);
    assert_eq!(api::call(&mut rt, HOLDER_VALUE, &[direct]), text);

    let items = api::get_static(&mut rt, ITEM_REGISTRY);
    let stone = api::get_static(&mut rt, STONE_ITEM);
    let reference = api::call(&mut rt, WRAP_AS_HOLDER, &[items, stone]);
    assert_eq!(api::call(&mut rt, HOLDER_VALUE, &[reference]), stone);
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);

    // An entry no registry holds: null, as a holder not yet bound, not a missed call.
    let missing = rt.new_object("net/minecraft/core/Holder$Reference");
    let registry = rt.string("item");
    let id = rt.string("missing:thing");
    rt.put_field(missing, "$registry", registry);
    rt.put_field(missing, "$id", id);
    assert_eq!(api::call(&mut rt, HOLDER_VALUE, &[missing]), V::NULL);
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);

    // A holder object of no known kind still answers its value if it holds one, else null.
    let empty = rt.new_object("net/minecraft/core/Holder");
    assert_eq!(api::call(&mut rt, HOLDER_VALUE, &[empty]), V::NULL);
    let held = rt.new_object("net/minecraft/core/Holder");
    rt.put_field(held, "$value", text);
    assert_eq!(api::call(&mut rt, HOLDER_VALUE, &[held]), text);
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);
}

/// A payload's `type()` is its `TYPE` static (a mod's, initialized with its payload class), and
/// for a payload class with no known type a stable type of its own (never null); NeoForge's own
/// payloads keep their channel.
#[test]
fn a_payloads_type_is_its_type_static_or_a_fallback() {
    let mut rt = Rt::new();
    sunrise_compat::install();
    let ns = rt.string("appleskin");
    let path = rt.string("exhaustion");
    let location = api::call(&mut rt, RESOURCE_LOCATION, &[ns, path]);
    let ty = rt.new_object(PAYLOAD_TYPE_CLASS);
    api::call(&mut rt, TYPE_INIT, &[ty, location]);
    rt.statics
        .insert("squeek/appleskin/network/MessageExhaustionSync.TYPE", ty);
    let payload = rt.new_object("squeek/appleskin/network/MessageExhaustionSync");
    assert_eq!(api::call(&mut rt, TYPE_OF, &[payload]), ty);
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);

    let bare = rt.new_object("net/minecraft/network/protocol/common/custom/CustomPacketPayload");
    let fallback = api::call(&mut rt, TYPE_OF, &[bare]);
    assert_ne!(fallback.r(), 0);
    let id = api::call(&mut rt, TYPE_ID, &[fallback]);
    assert!(rt.str_of(id).is_some());
    assert_eq!(api::call(&mut rt, TYPE_OF, &[bare]), fallback);
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);

    let neo = rt.new_object("net/neoforged/neoforge/network/payload/MinecraftRegisterPayload");
    let neo_type = api::call(&mut rt, TYPE_OF, &[neo]);
    let channel = api::call(&mut rt, TYPE_ID, &[neo_type]);
    assert_eq!(rt.str_of(channel), Some("minecraft:register"));
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);
}

/// The debug text event's left list is a mutable list the listener adds its line to, and reading
/// it again gives the same list.
#[test]
fn debug_text_left_is_a_mutable_list() {
    let mut rt = Rt::new();
    sunrise_compat::install();
    let event = rt.new_object(DEBUG_TEXT);
    let left = api::call(&mut rt, GET_LEFT, &[event]);
    assert_ne!(left.r(), 0);
    let line = rt.string("hunger: 20, sat: 5.0, exh: 0.0/4.0");
    api::call(&mut rt, LIST_ADD, &[left, line]);
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);
    let again = api::call(&mut rt, GET_LEFT, &[event]);
    assert_eq!(again, left);
    assert_eq!(jutil::elements(&rt, again), vec![line]);

    // An event already carrying a left list keeps it.
    let existing_event = rt.new_object(DEBUG_TEXT);
    let existing = rt.string("existing");
    let list = jutil::new_list(&mut rt, vec![existing]);
    rt.put_field(existing_event, "$left", list);
    assert_eq!(api::call(&mut rt, GET_LEFT, &[existing_event]), list);
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);
}
