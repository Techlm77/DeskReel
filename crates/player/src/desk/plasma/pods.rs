//! PipeWire's way of describing pictures: small binary objects called pods.

use anyhow::{Result, anyhow};
use deskreel_core::fit::Size;
use pipewire::spa;
use spa::param::ParamType;
use spa::param::format::{FormatProperties, MediaSubtype, MediaType};
use spa::param::video::VideoFormat;
use spa::pod::serialize::PodSerializer;
use spa::pod::{ChoiceValue, Object, Pod, Property, PropertyFlags, Value, object, property};
use spa::utils::{Choice, ChoiceEnum, ChoiceFlags, Fraction, Id, Rectangle, SpaTypes};

use super::stream::Picture;

pub struct Bytes(Vec<u8>);

impl Bytes {
    fn of(object: Object) -> Result<Self> {
        let written = PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &Value::Object(object));
        Ok(Bytes(written.map_err(|e| anyhow!("describing the pictures: {e:?}"))?.0.into_inner()))
    }

    pub fn pod(&self) -> &Pod {
        Pod::from_bytes(&self.0).expect("made by the serializer a moment ago")
    }
}

/// The one format there is: the pictures exist already, there is nothing to choose from.
pub fn format(size: Size, modifier: Option<u64>) -> Result<Bytes> {
    let mut object = object!(
        SpaTypes::ObjectParamFormat,
        ParamType::EnumFormat,
        property!(FormatProperties::MediaType, Id, MediaType::Video),
        property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
        property!(FormatProperties::VideoFormat, Id, VideoFormat::BGRx),
    );
    if let Some(modifier) = modifier {
        object.properties.push(Property {
            key: FormatProperties::VideoModifier.as_raw(),
            flags: PropertyFlags::MANDATORY,
            value: Value::Long(modifier as i64),
        });
    }
    object.properties.push(property!(
        FormatProperties::VideoSize,
        Value::Rectangle(Rectangle { width: size.width, height: size.height })
    ));
    // "0 of 1": pictures come when they come
    object.properties.push(property!(FormatProperties::VideoFramerate, Value::Fraction(Fraction { num: 0, denom: 1 })));
    Bytes::of(object)
}

/// How the pictures lie in memory, and how many there are.
pub fn buffers(picture: &Picture, count: usize) -> Result<Bytes> {
    let kind = if picture.on_card { spa::buffer::DataType::DmaBuf } else { spa::buffer::DataType::MemFd };
    let int = |key: u32, n: i32| Property { key, flags: PropertyFlags::empty(), value: Value::Int(n) };
    let stride = picture.planes.first().map_or(0, |p| p.stride);
    Bytes::of(Object {
        type_: SpaTypes::ObjectParamBuffers.as_raw(),
        id: ParamType::Buffers.as_raw(),
        properties: vec![
            int(spa::sys::SPA_PARAM_BUFFERS_buffers, count as i32),
            int(spa::sys::SPA_PARAM_BUFFERS_blocks, picture.planes.len() as i32),
            int(spa::sys::SPA_PARAM_BUFFERS_size, (stride * picture.size.height) as i32),
            int(spa::sys::SPA_PARAM_BUFFERS_stride, stride as i32),
            Property {
                key: spa::sys::SPA_PARAM_BUFFERS_dataType,
                flags: PropertyFlags::empty(),
                value: Value::Choice(ChoiceValue::Int(Choice(
                    ChoiceFlags::empty(),
                    ChoiceEnum::Flags { default: 1 << kind.as_raw(), flags: vec![1 << kind.as_raw()] },
                ))),
            },
        ],
    })
}

/// Room for each picture's number and time.
pub fn header() -> Result<Bytes> {
    Bytes::of(Object {
        type_: SpaTypes::ObjectParamMeta.as_raw(),
        id: ParamType::Meta.as_raw(),
        properties: vec![
            Property {
                key: spa::sys::SPA_PARAM_META_type,
                flags: PropertyFlags::empty(),
                value: Value::Id(Id(spa::sys::SPA_META_Header)),
            },
            Property {
                key: spa::sys::SPA_PARAM_META_size,
                flags: PropertyFlags::empty(),
                value: Value::Int(std::mem::size_of::<spa::sys::spa_meta_header>() as i32),
            },
        ],
    })
}
