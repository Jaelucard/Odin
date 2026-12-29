from pathlib import Path
import argparse
import hashlib
import json
import os
import subprocess
import sys
import tempfile

HEADER=r'''#include "odin_engine.h"
OdinFrame provide_pixels(uint32_t width, uint32_t height, unsigned int sequence);
size_t allocated_count(void);
size_t released_count(void);
size_t released_bytes(void);
'''

PROVIDER=r'''#include "Bridge.h"
#include <stdlib.h>
#include <stdatomic.h>
#include <string.h>

static _Atomic size_t allocated;
static _Atomic size_t released;
static _Atomic size_t released_size;
static _Atomic(const uint8_t *) active[128];

OdinFrame provide_pixels(uint32_t width, uint32_t height, unsigned int sequence) {
    size_t size = (size_t)width * height * 4;
    uint8_t *bytes = malloc(size);
    if (!bytes || size != 14745600) abort();
    memset(bytes, 40 + sequence % 155, size);
    for (size_t j=3; j<size; j+=4) bytes[j]=255;
    size_t id = atomic_fetch_add(&allocated, 1);
    if (id >= 128) abort();
    atomic_store(&active[id], bytes);
    return (OdinFrame){ .bytes = bytes, .width = width, .height = height };
}

void odin_free_pixels(const uint8_t *bytes, size_t length) {
    if (!bytes || length != 14745600) abort();
    for (size_t i=0; i<128; ++i) {
        const uint8_t *expected = bytes;
        if (atomic_compare_exchange_strong(&active[i], &expected, NULL)) {
            free((void *)bytes);
            atomic_fetch_add(&released, 1);
            atomic_fetch_add(&released_size, length);
            return;
        }
    }
    abort();
}

size_t allocated_count(void) { return atomic_load(&allocated); }
size_t released_count(void) { return atomic_load(&released); }
size_t released_bytes(void) { return atomic_load(&released_size); }
'''

SWIFT=r'''import Foundation
import AppKit
import QuartzCore
import CoreGraphics

@MainActor
final class ServoEngine {
    func attached(_ surface: ServoSurface) { fatalError("A window was attached") }
    func resized(_ surface: ServoSurface) { precondition(surface.window == nil) }
    func focused(_ surface: ServoSurface, _ focused: Bool) { fatalError("No focus allowed") }
    func pointer(_ surface: ServoSurface, _ action: Int32, _ point: CGPoint, _ button: UInt16, _ dx: CGFloat, _ dy: CGFloat, _ flags: UInt32) { fatalError("No input allowed") }
    func keyboard(_ surface: ServoSurface, _ down: Bool, _ value: String, _ code: String, _ flags: UInt32, _ repeated: Bool) { fatalError("No input allowed") }
}

@main
struct SurfaceRegression {
    @MainActor static func main() {
        let owner=ServoEngine()
        let root=NSView(frame:NSRect(x:0,y:0,width:1280,height:720))
        root.wantsLayer=true
        let views=(0..<24).map { ServoSurface(key:PageKey(profile:"synthetic",tab:String($0)),owner:owner) }
        let cg=CGContext(data:nil,width:2560,height:1440,bitsPerComponent:8,bytesPerRow:2560*4,space:CGColorSpaceCreateDeviceRGB(),bitmapInfo:CGImageAlphaInfo.premultipliedLast.rawValue)!
        cg.scaleBy(x:2,y:2)
        var checks=0
        var failures=0
        var marks=[[String:Int]]()
        var mismatches=[[Int]]()
        for round in 0..<3 {
            for i in 0..<24 {
                let v=views[i]
                let index=round*24+i
                autoreleasepool {
                    v.frame=root.bounds
                    root.addSubview(v)
                    v.wantsLayer=true
                    let layer=v.layer!
                    layer.contentsScale=2
                    precondition(v.window==nil && layer.contentsScale==2)
                    precondition(v.present(provide_pixels(2560,1440,UInt32(index))))
                    layer.setNeedsDisplay()
                    layer.displayIfNeeded()
                    CATransaction.flush()
                    precondition(layer.contents != nil)
                    cg.clear(root.bounds)
                    layer.render(in:cg)
                    cg.flush()
                    let rgba=cg.data!.assumingMemoryBound(to:UInt8.self)
                    for (x,y) in [(8,8),(2551,8),(1280,720),(8,1431),(2551,1431)] {
                        let p=(y*2560+x)*4
                        let v=Int(rgba[p])
                        let a=Int(rgba[p+3])
                        if abs(v-(40+index))>1 || a != 255 { mismatches.append([index,x,y,40+index,v,a]) }
                        checks+=1
                    }
                }
                if i==7 || i==23 {
                    marks.append(["frame":index+1,"live":allocated_count()-released_count(),"released":released_count()])
                }
                autoreleasepool {
                    v.clear()
                    v.removeFromSuperview()
                    CATransaction.flush()
                }
                if allocated_count() != released_count() { failures+=1 }
            }
        }
        precondition(views.allSatisfy { $0.superview == nil && $0.window == nil })
        let ok=failures==0 && mismatches.isEmpty && allocated_count()==72 && released_count()==72 && released_bytes()==72*14745600
        let result:[String:Any]=["pass":ok,"frames":allocated_count(),"callbacks":released_count(),"released_bytes":released_bytes(),"outstanding":allocated_count()-released_count(),"redraw_checks":checks,"redraw_failures":mismatches.count,"mismatch_sample":Array(mismatches.prefix(3)),"clears_with_unreleased_frames":failures,"before_clear":marks]
        withExtendedLifetime(views) { FileHandle.standardOutput.write(try! JSONSerialization.data(withJSONObject:result,options:.sortedKeys)) }
        if !ok { exit(1) }
    }
}
'''

def digest(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()

def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--source",type=Path,required=True)
    parser.add_argument("--out",type=Path,required=True)
    args=parser.parse_args()
    source=args.source.resolve(strict=True)
    dest=args.out.resolve()
    dest.mkdir(mode=0o700,parents=True,exist_ok=False)
    sources=[source/p for p in ("engine/mac/ServoSurface.swift","shared/Browser.swift","engine/include/odin_engine.h")]
    manifest={str(p.relative_to(source)):digest(p) for p in sources}
    with tempfile.TemporaryDirectory(dir=dest) as home:
        env=dict(os.environ,HOME=home,TMPDIR=home,CLANG_MODULE_CACHE_PATH=home+"/modules",MACOSX_DEPLOYMENT_TARGET="14.0")
        env["SDKROOT"]=subprocess.check_output(["xcrun","--sdk","macosx","--show-sdk-path"],text=True,env=env).strip()
        d=Path(home)
        for name,body in [("SurfaceTest.swift",SWIFT),("Bridge.h",HEADER),("Provider.c",PROVIDER)]:
            (d/name).write_text(body)
        cmds=[["xcrun","clang","-std=c11","-O2","-I",str(sources[2].parent),"-c","Provider.c","-o","Provider.o"],
              ["xcrun","swiftc","-swift-version","5","-O","-parse-as-library","-I",str(sources[2].parent),"-import-objc-header","Bridge.h",str(sources[0]),str(sources[1]),"SurfaceTest.swift","Provider.o","-o","SurfaceTest"]]
        (dest/"compile.json").write_text(json.dumps({"commands":cmds,"inputs":manifest,"script":digest(Path(__file__))},indent=2))
        with (dest/"compile.log").open('xb') as f:
            for command in cmds:
                subprocess.run(command,cwd=d,env=env,stdout=f,stderr=subprocess.STDOUT,stdin=subprocess.DEVNULL,timeout=130,check=True)
        result=subprocess.run(["./SurfaceTest"],cwd=d,env=env,stdin=subprocess.DEVNULL,capture_output=True,timeout=90)
        (dest/"stderr.log").write_bytes(result.stderr)
        (dest/"status").write_text(str(result.returncode)+"\n")
        (dest/"result.json").write_bytes(result.stdout+b"\n")
        print(result.stdout.decode(),flush=True)
        if result.returncode:
            raise SystemExit(1)
        data=json.loads(result.stdout)
        if not data["pass"] or data["redraw_checks"]!=360 or data["callbacks"]!=72 or data["frames"]!=72:
            raise RuntimeError("incomplete release or redraw evidence")

if __name__=="__main__":
    main()
