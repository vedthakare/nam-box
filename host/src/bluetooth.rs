//! Bluetooth speakers, through BlueZ. Pairing needs no code: the box says it has no
//! screen or buttons, which is how speakers expect to be paired.

/// A speaker or headphones.
#[derive(Clone, Debug, PartialEq)]
pub struct Speaker {
    /// Six pairs of hex digits, such as `AA:BB:CC:DD:EE:FF`.
    pub address: String,
    pub name: String,
    pub paired: bool,
    pub connected: bool,
}

#[cfg(target_os = "linux")]
pub use linux::Bluetooth;
#[cfg(target_os = "linux")]
pub(crate) use linux::{speaker, Objects, ADAPTER, DEVICE};

#[cfg(target_os = "linux")]
mod linux {
    use super::Speaker;
    use std::collections::HashMap;
    use std::time::Duration;
    use tokio::time::timeout;
    use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
    use zbus::{Connection, Proxy};

    type Result<T = ()> = std::result::Result<T, String>;
    pub(crate) type Objects =
        HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

    pub(crate) const DEVICE: &str = "org.bluez.Device1";
    pub(crate) const ADAPTER: &str = "org.bluez.Adapter1";
    const AGENT: &str = "/nambox/agent";
    /// The service that every speaker has: receiving stereo sound.
    const SPEAKER: &str = "0000110b-0000-1000-8000-00805f9b34fb";
    const SCAN: Duration = Duration::from_secs(12);

    /// Answers BlueZ's questions about pairings this began. `phones.rs` answers for the rest.
    struct Agent;

    #[zbus::interface(name = "org.bluez.Agent1")]
    impl Agent {
        fn release(&self) {}
        fn request_confirmation(&self, _device: ObjectPath<'_>, _passkey: u32) {}
        fn request_authorization(&self, _device: ObjectPath<'_>) {}
        fn authorize_service(&self, _device: ObjectPath<'_>, _uuid: String) {}
        fn cancel(&self) {}
    }

    /// Nothing is reached until it is first needed, so a Pi without Bluetooth works.
    #[derive(Default)]
    pub struct Bluetooth(tokio::sync::Mutex<Option<Connection>>);

    impl Bluetooth {
        async fn bus(&self) -> Result<Connection> {
            let mut held = self.0.lock().await;
            if let Some(bus) = held.as_ref() {
                return Ok(bus.clone());
            }
            let fail = |e: zbus::Error| format!("Bluetooth is not available: {e}");
            let bus = Connection::system().await.map_err(fail)?;
            bus.object_server().at(AGENT, Agent).await.map_err(fail)?;
            *held = Some(bus.clone());
            Ok(bus)
        }

        async fn objects(&self) -> Result<Objects> {
            let bus = self.bus().await?;
            let all = Proxy::new(&bus, "org.bluez", "/", "org.freedesktop.DBus.ObjectManager")
                .await
                .map_err(plain)?;
            all.call("GetManagedObjects", &()).await.map_err(plain)
        }

        /// The Bluetooth radio, switched on.
        async fn adapter(&self) -> Result<Proxy<'static>> {
            let path = self
                .objects()
                .await?
                .into_iter()
                .find(|(_, has)| has.contains_key(ADAPTER))
                .ok_or("This box has no Bluetooth")?
                .0;
            let bus = self.bus().await?;
            let adapter = Proxy::new_owned(bus, "org.bluez", path, ADAPTER)
                .await
                .map_err(plain)?;
            adapter
                .set_property("Powered", true)
                .await
                .map_err(|e| format!("Bluetooth could not be switched on: {e}"))?;
            Ok(adapter)
        }

        /// Every speaker BlueZ knows of. Empty if there is no Bluetooth.
        pub async fn speakers(&self) -> Vec<Speaker> {
            let mut found: Vec<Speaker> = self
                .objects()
                .await
                .unwrap_or_default()
                .into_values()
                .filter_map(|mut has| speaker(&has.remove(DEVICE)?))
                .collect();
            found.sort_by(|a, b| {
                (b.connected, b.paired, &a.name).cmp(&(a.connected, a.paired, &b.name))
            });
            found
        }

        /// Look for speakers that are ready to pair. Returns when the search is over.
        pub async fn scan(&self) -> Result {
            let adapter = self.adapter().await?;
            let only = HashMap::from([("Transport", Value::from("bredr"))]);
            // Only narrows the search, so carry on without it.
            let _ = adapter
                .call::<_, _, ()>("SetDiscoveryFilter", &(only,))
                .await;
            adapter
                .call::<_, _, ()>("StartDiscovery", &())
                .await
                .map_err(plain)?;
            tokio::time::sleep(SCAN).await;
            let _ = adapter.call::<_, _, ()>("StopDiscovery", &()).await;
            Ok(())
        }

        /// Pair if needed, then connect.
        pub async fn connect(&self, address: &str) -> Result {
            let adapter = self.adapter().await?;
            let bus = self.bus().await?;
            let end = format!("/dev_{}", address.replace(':', "_"));
            let (path, has) = self
                .objects()
                .await?
                .into_iter()
                .find(|(path, has)| path.ends_with(&end) && has.contains_key(DEVICE))
                .ok_or("That speaker is out of reach. Switch it on and search again")?;
            let known = speaker(&has[DEVICE]);
            let name = known.as_ref().map_or(address, |s| &s.name).to_string();
            let device = Proxy::new_owned(bus.clone(), "org.bluez", path, DEVICE)
                .await
                .map_err(plain)?;
            if !known.as_ref().is_some_and(|s| s.paired) {
                let agents = Proxy::new(&bus, "org.bluez", "/org/bluez", "org.bluez.AgentManager1")
                    .await
                    .map_err(plain)?;
                let agent = ObjectPath::try_from(AGENT).map_err(|e| e.to_string())?;
                // Fails when it is already registered, which is fine.
                let _ = agents
                    .call::<_, _, ()>("RegisterAgent", &(&agent, "NoInputNoOutput"))
                    .await;
                // Searching gets in the way of pairing.
                let _ = adapter.call::<_, _, ()>("StopDiscovery", &()).await;
                let pair = device.call::<_, _, ()>("Pair", &());
                match timeout(Duration::from_secs(30), pair).await {
                    Ok(Ok(())) => {}
                    _ => {
                        return Err(format!(
                            "{name} would not pair. Hold its Bluetooth button until it blinks, then try again"
                        ))
                    }
                }
                // Lets the speaker reconnect by itself.
                let _ = device.set_property("Trusted", true).await;
            }
            if known.is_some_and(|s| s.connected) {
                return Ok(());
            }
            let connect = device.call::<_, _, ()>("Connect", &());
            match timeout(Duration::from_secs(20), connect).await {
                Ok(Ok(())) => Ok(()),
                _ => Err(format!(
                    "{name} did not answer. Check that it is on, close by and not connected to something else"
                )),
            }
        }
    }

    fn plain(error: zbus::Error) -> String {
        format!("Bluetooth: {error}")
    }

    /// Read a device's properties, if it is something that plays sound.
    pub(crate) fn speaker(has: &HashMap<String, OwnedValue>) -> Option<Speaker> {
        let text = |key| has.get(key).and_then(|v| <&str>::try_from(v).ok());
        let flag = |key| has.get(key).is_some_and(|v| bool::try_from(v) == Ok(true));
        let services = has.get("UUIDs").and_then(|v| v.try_clone().ok());
        let services = services
            .and_then(|v| Vec::<String>::try_from(v).ok())
            .unwrap_or_default();
        // Before pairing, some speakers only show what kind of thing they are.
        let sounds = services.iter().any(|s| s == SPEAKER)
            || text("Icon").is_some_and(|icon| icon.starts_with("audio-"));
        sounds.then_some(Speaker {
            address: text("Address")?.into(),
            name: text("Alias").or(text("Name")).unwrap_or("Speaker").into(),
            paired: flag("Paired"),
            connected: flag("Connected"),
        })
    }
}

#[cfg(not(target_os = "linux"))]
#[derive(Default)]
pub struct Bluetooth;

#[cfg(not(target_os = "linux"))]
impl Bluetooth {
    const WHY: &'static str = "Bluetooth output needs Linux, such as Raspberry Pi OS";

    pub async fn speakers(&self) -> Vec<Speaker> {
        Vec::new()
    }
    pub async fn scan(&self) -> Result<(), String> {
        Err(Self::WHY.into())
    }
    pub async fn connect(&self, _address: &str) -> Result<(), String> {
        Err(Self::WHY.into())
    }
}
