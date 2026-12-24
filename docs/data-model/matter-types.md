# Matter types

[← Data model](README.md) · code: `src/matter/protocol.rs`, `src/matter/clusters/`, `src/matter/commands.rs`,
`src/matter/cache.rs`

The rule in `matter/`: **no bare numbers in the API**. Ids are newtypes; attributes and commands are types, so reading
the wrong type or writing a read-only attribute doesn't compile.

## Node model

```mermaid
classDiagram
    class MatterNode {
        NodeId node_id
        Option~String~ date_commissioned
        Option~String~ last_interview
        u32 interview_version
        bool available
        bool is_bridge
        HashMap~AttributePath, Value~ attributes
        +attribute(endpoint) OptionalValue
        +accepts(endpoint) OptionalBool
    }
    class AttributePath {
        EndpointId endpoint_id
        u32 cluster_id
        u32 attribute_id
        +to_string() String
    }
    class NodeId {
        u64
    }
    class EndpointId {
        u16
    }
    MatterNode --> NodeId
    MatterNode --> AttributePath
    AttributePath --> EndpointId
```

- `attributes` is the flat map matterjs-server sends: `"1/6/0": true`. `AttributePath` parses and prints that string
  form (`serde_with::SerializeDisplay` / `DeserializeFromStr`).
- **Integers are exact.** `serde_json` parses into `u64`/`i64` without going through `f64`, so 64-bit node ids,
  fabric ids, event numbers and timestamps are safe.
- `MatterNode::attribute::<A>(ep)` returns `Ok(None)` when absent and `Err` when the value doesn't match `A::Value`.
- `MatterNode::accepts::<C>(ep)` reads the cluster's `AcceptedCommandList` (0xFFF9) and checks `C::COMMAND_ID`.

## Protocol envelope

```mermaid
classDiagram
    class WsCommand {
        <<trait>>
        const NAME
        type Response
    }
    class Request~C~ {
        u64 message_id as string
        str command
        C args
    }
    class Incoming {
        <<untagged, tried in order>>
        Error(ErrorResponse)
        Success(SuccessResponse)
        Event(MatterEvent)
        UnknownEvent(event)
        ServerInfo(ServerInfo)
    }
    class MatterEvent {
        <<tag event, content data>>
        NodeAdded(MatterNode)
        NodeUpdated(MatterNode)
        NodeRemoved(NodeId)
        AttributeUpdated(node, path, value)
        EndpointAdded(EndpointRef)
        EndpointRemoved(EndpointRef)
        NodeEvent(NodeEvent)
        ServerInfoUpdated(ServerInfo)
        ServerShutdown
    }
    class ErrorResponse {
        u64 message_id
        ErrorCode error_code
        Option~String~ details
        Option~Status~ status
        Option~u8~ cluster_status
        Option~CommissionFailureReason~ reason
    }
    class ServerInfo {
        u32 schema_version
        u32 min_supported_schema_version
        Option~String~ sdk_version
        Option~u64~ fabric_id
        Option~u64~ compressed_fabric_id
        bool wifi_credentials_set
        bool thread_credentials_set
        bool bluetooth_enabled
        +is_compatible() bool
    }
    WsCommand <|.. Request : C implements
    Incoming --> MatterEvent
    Incoming --> ErrorResponse
    Incoming --> ServerInfo
```

`WsCommand` implementations:

| Type | `NAME` | `Response` |
|---|---|---|
| `StartListening` (unit struct, `args: null`) | `start_listening` | `Nodes` (`Vec<MatterNode>`, malformed nodes skipped) |
| `DeviceCommand<'a, C: ClusterCommand>` | `device_command` | `C::Response` |
| `WriteAttribute<'a, A: WritableAttribute>` | `write_attribute` | `Vec<WriteResult {Path, Status}>` |
| `CommissionWithCode` | `commission_with_code` | `MatterNode` |
| `CommissionOnNetwork` | `commission_on_network` | `MatterNode` |
| `ParseOnboardingPayload` | `parse_onboarding_payload` | `OnboardingPayload` (`qr {payloads}` or `manual {}`) |
| `SetWifiCredentials` | `set_wifi_credentials` | ignored |
| `SetThreadDataset` | `set_thread_dataset` | ignored |
| `RemoveNode` | `remove_node` | ignored |

`ErrorCode` and `Status` are `num_enum` enums with a catch-all `Other(n)`, so unknown codes never fail parsing.
`CommissionFailureReason` uses `#[serde(other)]`.

## Typed clusters

```mermaid
classDiagram
    class ClusterAttribute {
        <<trait>>
        const CLUSTER_ID u32
        const ATTRIBUTE_ID u32
        type Value
    }
    class WritableAttribute {
        <<marker trait>>
    }
    class ClusterCommand {
        <<trait>>
        const CLUSTER_ID u32
        const COMMAND_ID u32
        const NAME str
        type Response
    }
    ClusterAttribute <|-- WritableAttribute
    class OnOff {
        <<attribute 6/0, bool>>
    }
    class StartUpOnOff {
        <<attribute 6/16387, writable>>
    }
    class MoveToLevelWithOnOff {
        <<command 8/4>>
        u8 level
        Option~Duration~ transition_time
        OptionsBitmap options_mask
        OptionsBitmap options_override
    }
    ClusterAttribute <|.. OnOff
    WritableAttribute <|.. StartUpOnOff
    ClusterCommand <|.. MoveToLevelWithOnOff
```

Each cluster is a module in `src/matter/clusters/` with its `CLUSTER_ID`, and declares items with macros:

```rust
pub const CLUSTER_ID: u32 = 0x0006;

attribute!(OnOff, 0x0000, bool);
attribute!(OnTime, 0x4001, u16);
attribute!(StartUpOnOff, 0x4003, Option<StartUpOnOffEnum>, writable);

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct On {}                       // payload {} rather than null
command!(On, 0x01, "on");              // status-only: Response = ()

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]     // matter.js field names
pub struct OnWithTimedOff {
    pub on_off_control: OnOffControlBitmap,   // bitflags, sent as a number
    #[serde(serialize_with = "tenths")]
    pub on_time: Duration,
    #[serde(serialize_with = "tenths")]
    pub off_wait_time: Duration,
}
command!(OnWithTimedOff, 0x42, "onWithTimedOff");
```

Used as types:

```rust
let on: Option<bool> = node.attribute::<on_off::OnOff>(EndpointId(1))?;
matter.write_attribute::<on_off::StartUpOnOff>(node_id, EndpointId(1), &None).await?;   // previous
matter.invoke(node_id, EndpointId(1), &on_off::On {}).await?;
```

| Building block | Purpose |
|---|---|
| `attribute!(Name, id, Type[, writable])` | a unit struct implementing `ClusterAttribute` (and `WritableAttribute`) |
| `command!(Name, id, "jsName")` | `ClusterCommand` for a status-only command (`Response = ()`) |
| `numeric_bitmap!(Bitmap[, bits])` | `From` conversions so a `bitflags` type serializes as its number (bitflags' own serde writes names) |
| enums (`num_enum` + `#[num_enum(catch_all)] Other(n)`) | spec enums that never fail on unknown values |
| `tenths`, `optional_tenths`, `seconds` | `Duration` serializers (see [Unit conversions](../algorithms/unit-conversions.md#durations-on-the-wire)) |

## Clusters implemented

| Module | Id | Attributes | Commands |
|---|---|---|---|
| `identify` | 0x0003 | `IdentifyTime` (w) | `identify`, `triggerEffect` |
| `on_off` | 0x0006 | `OnOff`, `OnTime`, `StartUpOnOff` (w) | `off`, `on`, `toggle`, `onWithTimedOff` |
| `level_control` | 0x0008 | `CurrentLevel`, `MinLevel`, `MaxLevel`, `OnOffTransitionTime` (w), `OnTransitionTime` (w), `OffTransitionTime` (w) | `moveToLevel`, `moveToLevelWithOnOff` |
| `descriptor` | 0x001D | `DeviceTypeList`, `PartsList` | |
| `power_source` | 0x002F | `BatPercentRemaining` | |
| `bridged_device_basic_information` | 0x0039 | `Reachable` | |
| `boolean_state` | 0x0045 | `StateValue` | |
| `window_covering` | 0x0102 | `OperationalStatus`, `TargetPositionLiftPercent100ths`, `CurrentPositionLiftPercent100ths`, `CurrentPositionTiltPercent100ths` | `upOrOpen`, `downOrClose`, `stopMotion`, `goToLiftPercentage`, `goToTiltPercentage` |
| `thermostat` | 0x0201 | `LocalTemperature`, `OccupiedCooling/HeatingSetpoint` (w), `Min/Max Heat/Cool SetpointLimit`, `MinSetpointDeadBand`, `ControlSequenceOfOperation`, `SystemMode` (w), `ThermostatRunningState` | |
| `fan_control` | 0x0202 | `FanMode` (w), `FanModeSequence` | |
| `color_control` | 0x0300 | `CurrentHue`, `CurrentSaturation`, `CurrentX`, `CurrentY`, `ColorTemperatureMireds`, `ColorMode`, `EnhancedCurrentHue`, `ColorLoopActive`, `ColorTempPhysicalMin/MaxMireds` | `moveToHueAndSaturation`, `moveToColor`, `moveToColorTemperature`, `colorLoopSet` |
| `illuminance_measurement` | 0x0400 | `MeasuredValue` | |
| `pressure_measurement` | 0x0403 | `MeasuredValue` | |
| `temperature_measurement` | 0x0402 | `MeasuredValue` | |
| `relative_humidity_measurement` | 0x0405 | `MeasuredValue` | |
| `occupancy_sensing` | 0x0406 | `Occupancy` | |

Every id and type comes from the reference data model; see the [cluster reference](../matterjs-reference/clusters/README.md)
for the complete clusters. `matter/device_types.rs` has the `DeviceType` enum (the ids ghiotta-server recognizes,
plus `Other(u32)`).

## Cache types

| Type | Shape |
|---|---|
| `NodeSnapshot` | `{seq: u64, nodes: HashMap<NodeId, Arc<MatterNode>>}` |
| `NodeUpdate` | `{seq: u64, kind: Resynced \| Event(MatterEvent)}` |
| `ConnectionStatus` | `Connecting \| Connected(ServerInfo) \| Disconnected(String) \| Incompatible(ServerInfo)` |
