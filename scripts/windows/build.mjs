// 打包 Windows 版：Mac 上用 mingw 交叉编译成 x86_64 的 Windows 程序，组装后压成 zip；
// Windows 本机（MSVC 工具链）直接编译，组装后用 NSIS 打成 setup.exe 安装包。
// 两边都是：构建前端与 Rust（世界进程、管理服务、windows/ 的应用壳），带上 WebView2 的
// 加载器，整理成文件夹——exe 改名 AI小镇.exe，程序和数据进 resources\。
// 用 scripts/builtin-model/build.mjs --windows 编过内置模型的推理程序时一起打进包；模型文件不进包，用到时下载。
// 需要（Mac 交叉）：rustup target add x86_64-pc-windows-gnu --toolchain 1.88.0；brew install mingw-w64。
// 需要（Windows 本机）：VS 生成工具 + Windows SDK（应用壳的资源用 SDK 的 rc.exe 编，见 windows/build.rs）；NSIS。
// 用法：node scripts/windows/build.mjs [--skip-web] [--skip-rust]
// 产物：target/windows/AI小镇/ 与 target/windows/ai-town-<版本>-windows-x64.zip（Mac）；
//       target/windows/winpkg/ 与 target/windows/ai-town-<版本>-windows-x64-setup.exe（Windows 本机）。
// 没有代码签名：别的电脑第一次打开时 SmartScreen 会拦一下，点「更多信息 → 仍要运行」。
import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { stageAppBundle } from '../app-bundle.mjs'
import { MINGW, windowsDlls, windowsSystemDll } from './dlls.mjs'
import { makeIcon } from './icon.mjs'
import { zipFolder } from './zip.mjs'

const root = fileURLToPath(new URL('../../', import.meta.url))
const out = path.join(root, 'target/windows')
const work = path.join(out, 'work')
const args = process.argv.slice(2)
/** Windows 本机打包用 MSVC 工具链直接编；Mac 上用 mingw 交叉编译 GNU 目标 */
const NATIVE = process.platform === 'win32'
const TARGET = NATIVE ? 'x86_64-pc-windows-msvc' : 'x86_64-pc-windows-gnu'
const TOOLCHAIN = '1.88.0'
const APP_NAME = 'AI小镇'
/** 应用壳单独一个工作区（windows/），编译目录也分开 */
const SHELL_TARGET = path.join(root, 'target/windows-app')
/** Rust 产物名 → 包里 resources\ 下的名字（windows/src/runtime.rs 按这个名字找） */
const BINARIES = [
  ['host', 'town-host.exe'],
  ['town-manager', 'town-manager.exe'],
]
const LLAMA_SERVER = 'llama-server.exe'

function run(command, list, extra = {}) {
  console.log(`$ ${command} ${list.join(' ')}`)
  execFileSync(command, list, { stdio: 'inherit', cwd: root, ...extra })
}

function checkTools() {
  // 本机打包用默认工具链编 MSVC 目标；交叉编译用固定的 1.88.0 编 GNU 目标。
  const toolchain = NATIVE ? [] : ['--toolchain', TOOLCHAIN]
  const list = ['target', 'list', '--installed', ...toolchain]
  const installed = execFileSync('rustup', list, { encoding: 'utf8' })
  if (!installed.split('\n').includes(TARGET))
    throw Error(
      `缺少 Rust 的 Windows 目标：rustup target add ${TARGET}${NATIVE ? '' : ` --toolchain ${TOOLCHAIN}`}`
    )
  // 本机 MSVC 打包不需要 mingw；交叉编译才需要。
  if (NATIVE) return
  try {
    execFileSync(`${MINGW}-gcc`, ['--version'], { stdio: 'ignore' })
  } catch {
    throw Error('缺少 mingw 交叉编译器：brew install mingw-w64')
  }
}

function cargoEnv(extra = {}) {
  // 本机 MSVC 编译用默认链接器；交叉编译才要指定 mingw 的。
  if (NATIVE) return { ...process.env, ...extra }
  const key = TARGET.toUpperCase().replaceAll('-', '_')
  return {
    ...process.env,
    [`CARGO_TARGET_${key}_LINKER`]: `${MINGW}-gcc`,
    [`CC_${TARGET.replaceAll('-', '_')}`]: `${MINGW}-gcc`,
    [`AR_${TARGET.replaceAll('-', '_')}`]: `${MINGW}-ar`,
    ...extra,
  }
}

function buildRust(version, icon) {
  const env = cargoEnv()
  const release = ['build', '--locked', '--release', '--target', TARGET]
  run('cargo', [...release, '-p', 'host', '--bin', 'host'], { env })
  run('cargo', [...release, '-p', 'manager', '--bin', 'town-manager'], { env })
  // 交叉编译固定用 1.88.0；本机打包用默认工具链。
  const shell = NATIVE ? release : [`+${TOOLCHAIN}`, ...release]
  run(
    'cargo',
    [
      ...shell,
      '--manifest-path',
      path.join(root, 'windows/Cargo.toml'),
      '--target-dir',
      SHELL_TARGET,
    ],
    { env: cargoEnv({ AI_TOWN_WINDOWS_ICON: icon, AI_TOWN_VERSION: version }) }
  )
}

/** WebView2 的加载器：GNU 工具链下应用壳动态链接它，放在 exe 旁边。微软允许随应用分发，webview2-com-sys 自带一份 */
function webview2Loader() {
  const metadata = JSON.parse(
    execFileSync(
      'cargo',
      [
        ...(NATIVE ? [] : [`+${TOOLCHAIN}`]),
        'metadata',
        '--format-version',
        '1',
        '--locked',
        '--manifest-path',
        path.join(root, 'windows/Cargo.toml'),
        '--filter-platform',
        TARGET,
      ],
      { cwd: root, encoding: 'utf8', maxBuffer: 64 << 20 }
    )
  )
  const sys = metadata.packages.find((p) => p.name === 'webview2-com-sys')
  if (!sys) throw Error('应用壳的依赖里没有 webview2-com-sys')
  const loader = path.join(path.dirname(sys.manifest_path), 'x64/WebView2Loader.dll')
  if (!fs.existsSync(loader)) throw Error(`没找到 ${loader}`)
  return loader
}

/** Windows 上不能用的文件名、只差大小写的文件名（NTFS 不分大小写，会互相覆盖） */
function checkNames(files) {
  const reserved = /^(con|prn|aux|nul|com\d|lpt\d)(\..*)?$/i
  const seen = new Map()
  for (const file of files) {
    for (const part of file.split('/'))
      if (/[<>:"|?*\\]/.test(part) || /[. ]$/.test(part) || reserved.test(part))
        throw Error(`Windows 上不能用的文件名：${file}`)
    const key = file.toLowerCase()
    if (seen.has(key))
      throw Error(`只差大小写的两个文件在 Windows 上会互相覆盖：${seen.get(key)}、${file}`)
    seen.set(key, file)
  }
}

/**
 * AI小镇\ 里：AI小镇.exe 和 WebView2Loader.dll；resources\ 放命令行程序、页面、数据和启动页图标。
 * 内置模型的推理程序放在自带数据的 app\builtin-model\，管理服务把这个目录告诉世界进程。
 */
function assemble(splashIcon) {
  // 本机打包的文件夹名用 ASCII：NSIS 命令行传中文路径会出编码问题（见 installer.nsi 顶部说明）。
  const app = NATIVE ? path.join(out, 'winpkg') : path.join(out, APP_NAME)
  fs.rmSync(app, { recursive: true, force: true })
  const resources = path.join(app, 'resources')
  fs.mkdirSync(resources, { recursive: true })
  fs.copyFileSync(
    path.join(SHELL_TARGET, TARGET, 'release/AITown.exe'),
    path.join(app, `${APP_NAME}.exe`)
  )
  fs.copyFileSync(webview2Loader(), path.join(app, 'WebView2Loader.dll'))
  for (const [name, packed] of BINARIES) {
    const built = path.join(root, 'target', TARGET, 'release', `${name}.exe`)
    // 交叉编译的 GNU 程序带 mingw 的调试段，strip 一下；本机 MSVC 产物直接拷。
    if (NATIVE) fs.copyFileSync(built, path.join(resources, packed))
    else run(`${MINGW}-strip`, ['-o', path.join(resources, packed), built])
  }
  const files = stageAppBundle(resources)
  checkNames(files)
  fs.writeFileSync(path.join(resources, 'icon.png'), splashIcon)
  const server = path.join(root, 'target/builtin-model-windows', LLAMA_SERVER)
  const builtin = fs.existsSync(server)
  if (builtin) {
    fs.mkdirSync(path.join(resources, 'app/builtin-model'), { recursive: true })
    fs.copyFileSync(server, path.join(resources, 'app/builtin-model', LLAMA_SERVER))
  }
  return { app, files: files.length, builtin }
}

/** 包里每个程序都只能依赖系统自带的 DLL（应用壳另外依赖旁边的 WebView2Loader.dll） */
function checkBundle(app) {
  const required = [
    'resources/web/game.html',
    'resources/app/data/maps/2d-town/map.json',
    'resources/app/data/maps/spring-valley/map.json',
    'resources/app/data/maps/broken-towers/map.json',
    'resources/app/data/props/core/definitions.json',
    'resources/app/config/resident-library',
    'resources/app/config/features.json',
    'resources/app/config/application.json',
    'resources/app/licenses/LICENSE',
  ]
  for (const rel of required) {
    if (!fs.existsSync(path.join(app, rel))) throw Error(`安装包缺少 ${rel}`)
  }
}

function checkDlls(app) {
  const programs = []
  const walk = (dir) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name)
      if (entry.isDirectory()) walk(full)
      else if (/\.(exe|dll)$/i.test(entry.name)) programs.push(full)
    }
  }
  walk(app)
  for (const program of programs) {
    if (path.basename(program) === 'WebView2Loader.dll') continue
    const foreign = windowsDlls(program).filter(
      (dll) => !windowsSystemDll(dll) && dll !== 'webview2loader.dll'
    )
    if (foreign.length)
      throw Error(
        `${path.relative(out, program)} 还依赖这些 DLL，换台电脑打不开：${foreign.join('、')}`
      )
  }
}

function main() {
  checkTools()
  const version = JSON.parse(fs.readFileSync(path.join(root, 'package.json'), 'utf8')).version
  fs.rmSync(work, { recursive: true, force: true })
  fs.mkdirSync(work, { recursive: true })
  const icon = path.join(work, 'app.ico')
  const splashIcon = makeIcon(root, icon)
  // 本机 pnpm 是全局装的 .cmd 包装；Node 24 起不允许直接 spawn .cmd（EINVAL），
  // 经 cmd.exe 起。Mac 上按原样用 corepack。
  if (!args.includes('--skip-web'))
    run(NATIVE ? 'cmd.exe' : 'corepack', NATIVE ? ['/c', 'pnpm', 'build'] : ['pnpm', 'build'])
  if (!args.includes('--skip-rust')) buildRust(version, icon)
  const { app, files, builtin } = assemble(splashIcon)
  checkBundle(app)
  console.log(
    builtin
      ? '已带上内置模型的推理程序'
      : '没有编内置模型的推理程序（node scripts/builtin-model/build.mjs --windows），这个包不能用内置模型'
  )
  if (NATIVE) {
    // DLL 依赖检查要 mingw 的 objdump，本机没有；Rust 的 MSVC 产物只依赖系统自带的
    // DLL（UCRT 的 api-ms-win-crt-* 等），WebView2Loader.dll 已随包带上。
    console.log('本机 MSVC 打包：跳过 DLL 依赖检查（需要 mingw objdump，只在 Mac 交叉流程里跑）')
    const setup = installer(version, app, icon)
    const mb = (fs.statSync(setup).size / 1048576).toFixed(1)
    console.log(`\n文件夹：${path.relative(root, app)}（数据包 ${files} 个文件）`)
    console.log(`安装包：${path.relative(root, setup)}（${mb} MB，版本 ${version}）`)
  } else {
    checkDlls(app)
    const zip = path.join(out, `ai-town-${version}-windows-x64.zip`)
    fs.rmSync(zip, { force: true })
    const zipped = zipFolder(app, zip)
    const mb = (fs.statSync(zip).size / 1048576).toFixed(1)
    console.log(`\n文件夹：${path.relative(root, app)}（数据包 ${files} 个文件）`)
    console.log(`zip：${path.relative(root, zip)}（${mb} MB，${zipped} 个文件，版本 ${version}）`)
  }
  console.log('没有代码签名：别的电脑第一次打开时 SmartScreen 会拦一下，点「更多信息 → 仍要运行」')
}

/** NSIS 安装包：找 makensis（PATH → 常见安装位置），把组装好的文件夹打成 setup.exe */
function installer(version, app, icon) {
  const candidates = [
    'C:\\Program Files (x86)\\NSIS\\Bin\\makensis.exe',
    'C:\\Program Files\\NSIS\\Bin\\makensis.exe',
  ]
  const tool = candidates.find((p) => fs.existsSync(p)) ?? 'makensis'
  const setup = path.join(out, `ai-town-${version}-windows-x64-setup.exe`)
  fs.rmSync(setup, { force: true })
  run(tool, [
    `/DAPP_VERSION=${version}`,
    `/DSRCDIR=${app}`,
    `/DOUTFILE=${setup}`,
    `/DAPPICON=${icon}`,
    path.join(root, 'scripts', 'windows', 'installer.nsi'),
  ])
  if (!fs.existsSync(setup)) throw Error(`makensis 没有产出 ${setup}`)
  return setup
}

main()
