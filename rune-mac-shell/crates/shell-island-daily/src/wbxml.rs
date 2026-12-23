//! Pure-Rust MS-ASWBXML 1.3 binary encoder and decoder for Exchange ActiveSync 14.0.

/// MS-ASWBXML CodePage constants.
pub const PAGE_AIRSYNC: u8 = 0;
pub const PAGE_CALENDAR: u8 = 4;
pub const PAGE_FOLDER_HIERARCHY: u8 = 7;
pub const PAGE_PROVISION: u8 = 14;
pub const PAGE_AIRSYNC_BASE: u8 = 17;

/// One decoded/encoded MS-ASWBXML element node.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WbxmlNode {
    pub page: u8,
    pub tag: u8,
    pub value: String,
    pub children: Vec<WbxmlNode>,
}

impl WbxmlNode {
    /// Constructs a WBXML node on `(page, tag)`.
    pub fn new(page: u8, tag: u8, value: &str, children: Vec<WbxmlNode>) -> Self {
        Self {
            page,
            tag,
            value: value.to_owned(),
            children,
        }
    }

    /// Returns the first direct child matching `(page, tag)`.
    pub fn child(&self, page: u8, tag: u8) -> Option<&WbxmlNode> {
        self.children
            .iter()
            .find(|n| n.page == page && n.tag == tag)
    }

    /// Returns the text value of the first direct child matching `(page, tag)`, or `""`.
    pub fn text(&self, page: u8, tag: u8) -> &str {
        self.child(page, tag).map_or("", |n| n.value.as_str())
    }

    pub(crate) fn required(&self, page: u8, tag: u8) -> Result<&str, String> {
        let value = self.text(page, tag);
        if value.is_empty() {
            Err(invalid_wbxml_err())
        } else {
            Ok(value)
        }
    }
}

pub(crate) fn invalid_wbxml_err() -> String {
    "日历服务器返回的 Exchange ActiveSync 数据不完整，请稍后重试".to_owned()
}

/// Encodes a [`WbxmlNode`] tree into standard MS-ASWBXML 1.3 binary bytes.
pub fn encode_wbxml(root: &WbxmlNode) -> Vec<u8> {
    fn write_node(node: &WbxmlNode, page: &mut u8, out: &mut Vec<u8>) {
        if *page != node.page {
            out.extend([0x00, node.page]);
            *page = node.page;
        }
        let has_content = !node.value.is_empty() || !node.children.is_empty();
        out.push(node.tag | if has_content { 0x40 } else { 0x00 });
        if !node.value.is_empty() {
            out.push(0x03);
            out.extend_from_slice(node.value.as_bytes());
            out.push(0x00);
        }
        for child in &node.children {
            write_node(child, page, out);
        }
        if has_content {
            out.push(0x01);
        }
    }

    let mut bytes = vec![0x03, 0x01, 0x6a, 0x00];
    write_node(root, &mut 0, &mut bytes);
    bytes
}

/// Decodes MS-ASWBXML 1.3 binary bytes into a [`WbxmlNode`] tree, rejecting truncated or malformed streams.
pub fn decode_wbxml(bytes: &[u8]) -> Result<WbxmlNode, String> {
    fn read_mb_uint32(bytes: &[u8], at: &mut usize) -> Result<usize, String> {
        let mut value = 0usize;
        for _ in 0..5 {
            let b = *bytes.get(*at).ok_or_else(invalid_wbxml_err)?;
            *at += 1;
            value = value
                .checked_mul(128)
                .and_then(|v| v.checked_add(usize::from(b & 0x7f)))
                .ok_or_else(invalid_wbxml_err)?;
            if b & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(invalid_wbxml_err())
    }

    let mut at = 1usize;
    if bytes.first() != Some(&0x03)
        || read_mb_uint32(bytes, &mut at)? != 1
        || read_mb_uint32(bytes, &mut at)? != 106
        || read_mb_uint32(bytes, &mut at)? != 0
    {
        return Err(invalid_wbxml_err());
    }

    let mut page = 0u8;
    let mut stack = vec![WbxmlNode::default()];
    while at < bytes.len() {
        let token = bytes[at];
        at += 1;
        match token {
            0x00 => {
                page = *bytes.get(at).ok_or_else(invalid_wbxml_err)?;
                at += 1;
            }
            0x01 => {
                if stack.len() <= 1 {
                    return Err(invalid_wbxml_err());
                }
                if let Some(finished) = stack.pop()
                    && let Some(parent) = stack.last_mut()
                {
                    parent.children.push(finished);
                }
            }
            0x03 | 0xc3 => {
                if stack.len() <= 1 {
                    return Err(invalid_wbxml_err());
                }
                let len = if token == 0x03 {
                    bytes[at..]
                        .iter()
                        .position(|b| *b == 0)
                        .ok_or_else(invalid_wbxml_err)?
                } else {
                    read_mb_uint32(bytes, &mut at)?
                };
                let end = at
                    .checked_add(len)
                    .filter(|e| *e <= bytes.len())
                    .ok_or_else(invalid_wbxml_err)?;
                if let Some(top) = stack.last_mut() {
                    top.value
                        .push_str(&String::from_utf8_lossy(&bytes[at..end]));
                }
                at = end + usize::from(token == 0x03);
            }
            t if t & 0x80 == 0 && (t & 0x3f) >= 5 => {
                let elem = WbxmlNode::new(page, t & 0x3f, "", Vec::new());
                if t & 0x40 != 0 {
                    if stack.len() >= 64 {
                        return Err(invalid_wbxml_err());
                    }
                    stack.push(elem);
                } else if let Some(top) = stack.last_mut() {
                    top.children.push(elem);
                }
            }
            _ => return Err(invalid_wbxml_err()),
        }
    }

    if stack.len() != 1 || stack[0].children.len() != 1 {
        return Err(invalid_wbxml_err());
    }
    Ok(stack.pop().expect("root sentinel").children.remove(0))
}
