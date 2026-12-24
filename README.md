# Sketchfab & Fab 3D Model Downloader (Windows)

برنامهٔ سبک، سریع و تک‌فایل (`.exe`) برای ویندوز جهت دانلود کامل مدل‌های سه‌بعدی از **Sketchfab** و **Fab (Epic Games)** در تمام فرمت‌های پشتیبانی‌شده، همراه با **بررسی یکپارچگی و تعمیر خودکار مسیر تکسچرها و بافرهای مدل** تا هیچ مدلی بدون تکسچر یا با مسیر شکسته باز نشود.

A lightweight, single-file native Windows desktop application (with built-in CLI mode) written in Rust (`eframe`/`egui` + native Windows Schannel TLS) to download free and library-owned 3D models from **Sketchfab** and **Fab (`fab.com`)** across all supported formats, with post-download **3D model & texture integrity verification and automatic path repair**.

---

## قابلیت‌های کلیدی (Key Features)

1. **شروع دانلود مستقیم با لینک (Paste Link & Download)**
   - پشتیبانی از تمام فرمت‌های لینک `sketchfab.com/3d-models/...`، `sketchfab.com/models/...` و `fab.com/listings/...` (شامل لینک‌های چندزبانه مثل `/zh-cn/listings/...`).
   - امکان **دانلود یک‌کلیکی تمام فرمت‌ها** یا **بررسی لیست فرمت‌ها و انتخاب دلخواه** (`Inspect & Pick Formats`).

2. **پشتیبانی از تمام فرمت‌های موجود در Sketchfab و Fab**
   - **Sketchfab Data & Download API v3**: دریافت فرمت‌های `source` (فایل اصلی آپلودشده)، `gltf`، `glb` و `usdz`.
   - **Fab (Epic Games)**: شناسایی و دانلود تمام فرمت‌های عرضه شده در صفحهٔ محصول (`gltf`، `fbx`، `obj`، `usd`، `blender`، `maya`، `3ds-max`، `unreal-engine`، `unity`، `converted-files` و `additional-files`).
   - پشتیبانی هم‌زمان از دانلود مستقیم (`downloadUrl`) و سیستم مانیفست و چانک Epic BuildPatchServices (فرمت‌های باینری `0x44BEC00C` و JSON، مسیرهای `Chunks` تا `ChunksV5` و بررسی هش `SHA-1` تمام فایل‌های بازسازی‌شده).

3. **جلوگیری از ناقص افتادن تکسچرها (Complete Texture & Buffer Integrity Fixer)**
   - **دریافت خودکار `additional-files` در Fab**: در بسیاری از مدل‌های Fab، تکسچرهای PBR جدا از فایل `FBX` یا `OBJ` در بخش `additional-files` آپلود می‌شوند؛ برنامه به‌صورت خودکار این پک‌های جانبی را هم دانلود و استخراج می‌کند.
   - **glTF 2.0 (`.gltf` + `.bin`)**: بررسی وجود و اندازهٔ دقیق بایتی (ByteLength) فایل‌های `.bin`، اصلاح خودکار کاراکترهای `\` و کدگذاری `%20`، انتقال تکسچرهای پراکنده به پوشهٔ محلی `textures/` و بازنویسی تمیز JSON.
   - **GLB (`.glb`)**: اعتبارسنجی هدر باینری ۱۲ بایتی، چانک‌های `JSON` و `BIN` و وابستگی‌های خارجی.
   - **Wavefront OBJ + MTL (`.obj` / `.mtl`)**: اصلاح دستور `mtllib` و تمام دستورات تکسچر (`map_Kd`, `map_Bump`, `bump`, `map_Ks`, `map_Ns`, `map_Pr`, `map_Pm`, `norm`, `disp` با حفظ پارامترهایی مثل `-bm 1.0`) و حذف مسیرهای هاردکدشدهٔ سیستم سازنده (مانند `C:\Users\Artist\...`).
   - **Autodesk FBX (باینری نسخهٔ ۷۱۰۰ تا ۷۷۰۰+ و ASCII)**: خواندن مستقیم گره‌های `Objects -> Texture -> FileName / RelativeFilename` بدون دستکاری آفست‌های باینری `EndOffset`، شناسایی تایل‌های چندگانهٔ **UDIM** (`1001..1199` / `<UDIM>`) و چیدمان خودکار تکسچرها دقیقاً در مسیر مورد انتظار ایمپورترهای Blender، Unreal Engine، Unity، 3ds Max، Maya و Godot.

---

## راهنمای اتصال اکانت‌ها (Account Setup)

> **توجه:** این برنامه از API رسمی Sketchfab و احراز هویت رسمی Epic Games Launcher استفاده می‌کند و مدل‌های رایگان قابل دانلود و مدل‌های موجود در Library اکانت شما را دانلود می‌کند (قفل مدل‌های غیرقابل‌دانلود یا پولیِ خریداری‌نشده را دور نمی‌زند).

- **Sketchfab:**
  1. وارد `https://sketchfab.com/settings/password` شوید.
  2. مقدار **API Token** (رشتهٔ ۳۲ کاراکتری) را کپی کرده و در بخش `Settings & Accounts` برنامه ذخیره کنید.
- **Fab (`fab.com`):**
  1. در بخش `Settings & Accounts` روی `1. Open Epic Login` کلیک کنید و وارد اکانت Epic خود شوید.
  2. کد `authorizationCode` (یا کل متن JSON نمایش‌داده‌شده در صفحه) را کپی کرده، در کادر مربوطه Paste کنید و `2. Complete Login` را بزنید. توکن به‌صورت خودکار ذخیره و پیش از انقضا تمدید می‌شود.
  3. برای پکیج‌های اختصاصی `unreal-engine` یا مدل‌های پولی، ابتدا در سایت `fab.com` مدل در Library اکانت شما اضافه شده باشد.

---

## استفاده از خط فرمان (CLI Usage)

علاوه بر رابط گرافیکی (با دوبار کلیک روی فایل `.exe`)، می‌توانید از PowerShell یا CMD نیز استفاده کنید:

```powershell
# نمایش اطلاعات مدل و لیست تمام فرمت‌های موجود
fab-sketchfab-downloader.exe inspect "https://sketchfab.com/3d-models/..."
fab-sketchfab-downloader.exe inspect "https://www.fab.com/listings/..."

# دانلود کامل مدل + تمام فرمت‌ها + تکسچرهای همراه + تعمیر مسیرها
fab-sketchfab-downloader.exe download "https://www.fab.com/listings/..."

# دانلود فقط فرمت‌های مشخص در مسیر دلخواه
fab-sketchfab-downloader.exe download "https://www.fab.com/listings/..." --format gltf,fbx --out "D:\3DAssets"

# بررسی و تعمیر پوشهٔ مدل‌های دانلودشدهٔ قبلی روی دیسک
fab-sketchfab-downloader.exe verify "D:\3DAssets\MyModel"
```

---

## بیلد روی ویندوز (Building from Source)

```powershell
cargo test
cargo build --release
```

فایل اجرایی تک‌فایل و بهینه‌شده در مسیر `target\release\fab-sketchfab-downloader.exe` ساخته می‌شود و نیازی به نصب هیچ `.dll` یا Runtime اضافی ندارد.
