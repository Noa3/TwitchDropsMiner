//! Downloads the images of games and rewards, and keeps small copies of them on the disk.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use std::{fs, io};

use tokio::sync::Semaphore;

const MAX_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const MAX_DOWNLOADS: usize = 6;

/// A decoded image, using four bytes per pixel.
#[derive(Debug, Clone)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

#[derive(Clone)]
pub struct Images {
    client: reqwest::Client,
    dir: PathBuf,
    downloads: Arc<Semaphore>,
}

impl Images {
    pub fn new(data_dir: &Path, proxy: &str) -> Self {
        crate::util::init_tls();
        let mut builder = reqwest::Client::builder().timeout(Duration::from_secs(30));
        if let Ok(proxy) = reqwest::Proxy::all(proxy) {
            builder = builder.proxy(proxy);
        }
        let dir = data_dir.join("cache");
        remove_old_files(&dir);
        Self {
            client: builder.build().unwrap_or_default(),
            dir,
            downloads: Arc::new(Semaphore::new(MAX_DOWNLOADS)),
        }
    }

    /// Uses the proxy from the settings.
    pub fn client(&self) -> reqwest::Client {
        self.client.clone()
    }

    /// Returns nothing if the image isn't available right now.
    pub async fn load(self, url: String, max_size: (u32, u32)) -> Option<Picture> {
        let mut hasher = DefaultHasher::new();
        (&url, max_size).hash(&mut hasher);
        let path = self.dir.join(format!("{:016x}.png", hasher.finish()));
        let _permit = self.downloads.acquire().await.ok()?;
        let cached = path.clone();
        let picture = tokio::task::spawn_blocking(move || decode(&fs::read(cached).ok()?, None));
        if let Some(picture) = picture.await.ok()? {
            return Some(picture);
        }
        let response = self.client.get(&url).send().await.ok()?.error_for_status().ok()?;
        let data = response.bytes().await.ok()?;
        tokio::task::spawn_blocking(move || {
            let picture = decode(&data, Some(max_size))?;
            if let Err(error) = store(&path, &picture) {
                log::warn!("Failed to store an image: {error}");
            }
            Some(picture)
        })
        .await
        .ok()?
    }
}

fn decode(data: &[u8], max_size: Option<(u32, u32)>) -> Option<Picture> {
    let mut image = image::load_from_memory(data).ok()?;
    if let Some((width, height)) = max_size
        && (image.width() > width || image.height() > height)
    {
        image = image.resize(width, height, image::imageops::FilterType::Lanczos3);
    }
    let image = image.into_rgba8();
    Some(Picture { width: image.width(), height: image.height(), pixels: image.into_raw() })
}

fn store(path: &Path, picture: &Picture) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let format = image::ExtendedColorType::Rgba8;
    image::save_buffer(path, &picture.pixels, picture.width, picture.height, format)
        .map_err(io::Error::other)
}

/// Also removes the files of the Python version, which used the same folder.
fn remove_old_files(dir: &Path) {
    let now = SystemTime::now();
    for file in fs::read_dir(dir).into_iter().flatten().flatten() {
        let is_image = file.path().extension().is_some_and(|extension| extension == "png");
        let modified = file.metadata().and_then(|metadata| metadata.modified());
        let is_old = modified.is_ok_and(|at| now.duration_since(at).is_ok_and(|age| age > MAX_AGE));
        if is_image && is_old {
            let _ = fs::remove_file(file.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_are_shrunk_and_stored() {
        let mut data = io::Cursor::new(Vec::new());
        let image = image::DynamicImage::new_rgb8(400, 200);
        image.write_to(&mut data, image::ImageFormat::Png).unwrap();
        let picture = decode(data.get_ref(), Some((100, 100))).unwrap();
        assert_eq!((picture.width, picture.height, picture.pixels.len()), (100, 50, 100 * 50 * 4));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache/image.png");
        store(&path, &picture).unwrap();
        assert_eq!(decode(&fs::read(path).unwrap(), None).unwrap().pixels, picture.pixels);
        assert!(decode(b"<html>Not found</html>", None).is_none());
    }
}
