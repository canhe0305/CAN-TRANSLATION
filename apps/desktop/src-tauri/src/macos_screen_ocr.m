#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <Vision/Vision.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    char *text;
    double x;
    double y;
    double w;
    double h;
} CanOcrBox;

static char *dup_nsstring(NSString *s) {
    const char *utf8 = s.UTF8String ?: "";
    size_t len = strlen(utf8);
    char *out = (char *)malloc(len + 1);
    if (out) {
        memcpy(out, utf8, len + 1);
    }
    return out;
}

static int cgimage_to_bgra(CGImageRef img, uint32_t *out_w, uint32_t *out_h,
                           uint8_t **out_bgra, size_t *out_len) {
    size_t w = CGImageGetWidth(img);
    size_t h = CGImageGetHeight(img);
    if (w == 0 || h == 0) {
        return 0;
    }
    size_t bytes_per_row = w * 4;
    size_t total = bytes_per_row * h;
    uint8_t *buf = (uint8_t *)calloc(1, total);
    if (!buf) {
        return 0;
    }

    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    CGBitmapInfo info = (CGBitmapInfo)kCGBitmapByteOrder32Little |
                        (CGBitmapInfo)kCGImageAlphaPremultipliedFirst;
    CGContextRef ctx = CGBitmapContextCreate(buf, w, h, 8, bytes_per_row, cs, info);
    CGColorSpaceRelease(cs);
    if (!ctx) {
        free(buf);
        return 0;
    }
    CGContextDrawImage(ctx, CGRectMake(0, 0, (CGFloat)w, (CGFloat)h), img);
    CGContextRelease(ctx);

    *out_w = (uint32_t)w;
    *out_h = (uint32_t)h;
    *out_bgra = buf;
    *out_len = total;
    return 1;
}

static NSScreen *find_active_mouse_screen(void) {
    NSPoint mouseLoc = [NSEvent mouseLocation];
    for (NSScreen *screen in [NSScreen screens]) {
        if (NSPointInRect(mouseLoc, screen.frame)) {
            return screen;
        }
    }
    return [NSScreen mainScreen] ?: [NSScreen screens].firstObject;
}

static uint32_t screen_display_id(NSScreen *screen) {
    if (!screen) return 0;
    NSNumber *num = screen.deviceDescription[@"NSScreenNumber"];
    return num ? num.unsignedIntValue : 0;
}

int can_macos_capture_primary_screen(uint32_t *out_w, uint32_t *out_h, uint32_t *out_display_id,
                                     uint8_t **out_bgra, size_t *out_len, char **out_err) {
    if (@available(macOS 14.0, *)) {
        __block CGImageRef captured = NULL;
        __block NSString *errMsg = nil;
        __block NSScreen *targetScreen = nil;
        __block uint32_t targetDisplayId = 0;

        dispatch_block_t resolveScreen = ^{
            targetScreen = find_active_mouse_screen();
            targetDisplayId = screen_display_id(targetScreen);
        };
        if ([NSThread isMainThread]) {
            resolveScreen();
        } else {
            dispatch_sync(dispatch_get_main_queue(), resolveScreen);
        }

        CGFloat scale = targetScreen ? targetScreen.backingScaleFactor : 1.0;
        if (scale < 1.0) scale = 1.0;

        dispatch_semaphore_t sem = dispatch_semaphore_create(0);

        [SCShareableContent
            getShareableContentExcludingDesktopWindows:NO
                                   onScreenWindowsOnly:YES
                                     completionHandler:^(SCShareableContent *content,
                                                         NSError *error) {
                                         if (error) {
                                             errMsg = [NSString
                                                 stringWithFormat:
                                                     @"无法截屏（若「系统设置 → 隐私与安全性 → 录屏与系统录音」中已开启仍报错，请先选中 CAN TRANSLATE 点「-」移除后重新勾选）：%@",
                                                     error.localizedDescription ?: @"未知错误"];
                                             dispatch_semaphore_signal(sem);
                                             return;
                                         }
                                         SCDisplay *display = nil;
                                         if (targetDisplayId != 0) {
                                             for (SCDisplay *d in content.displays) {
                                                 if ((uint32_t)d.displayID == targetDisplayId) {
                                                     display = d;
                                                     break;
                                                 }
                                             }
                                         }
                                         if (!display) {
                                             display = content.displays.firstObject;
                                         }
                                         if (!display) {
                                             errMsg = @"未检测到可用显示器";
                                             dispatch_semaphore_signal(sem);
                                             return;
                                         }
                                         targetDisplayId = (uint32_t)display.displayID;
                                         SCContentFilter *filter = [[SCContentFilter alloc]
                                             initWithDisplay:display
                                            excludingWindows:@[]];
                                         SCStreamConfiguration *cfg =
                                             [[SCStreamConfiguration alloc] init];
                                         cfg.width = (size_t)(display.width * scale);
                                         cfg.height = (size_t)(display.height * scale);
                                         cfg.showsCursor = NO;
                                         cfg.capturesAudio = NO;

                                         [SCScreenshotManager
                                             captureImageWithFilter:filter
                                                      configuration:cfg
                                                  completionHandler:^(CGImageRef sampleImage,
                                                                      NSError *capErr) {
                                                      if (capErr || !sampleImage) {
                                                          errMsg = [NSString
                                                              stringWithFormat:
                                                                  @"ScreenCaptureKit 截屏失败：%@",
                                                                  capErr.localizedDescription
                                                                      ?: @"未返回图像"];
                                                      } else {
                                                          captured = CGImageRetain(sampleImage);
                                                      }
                                                      dispatch_semaphore_signal(sem);
                                                  }];
                                     }];

        dispatch_time_t timeout = dispatch_time(DISPATCH_TIME_NOW, (int64_t)(8 * NSEC_PER_SEC));
        if (dispatch_semaphore_wait(sem, timeout) != 0) {
            if (out_err) *out_err = dup_nsstring(@"截屏超时，请确认已授予「录屏与系统录音」权限");
            return 0;
        }
        if (!captured) {
            if (out_err) *out_err = dup_nsstring(errMsg ?: @"截屏失败");
            return 0;
        }
        int ok = cgimage_to_bgra(captured, out_w, out_h, out_bgra, out_len);
        CGImageRelease(captured);
        if (ok && out_display_id) {
            *out_display_id = targetDisplayId;
        }
        if (!ok && out_err) {
            *out_err = dup_nsstring(@"转换截屏像素缓冲失败");
        }
        return ok;
    } else {
        if (out_err) {
            *out_err = dup_nsstring(@"macOS 原生截屏 OCR 需要 macOS 14.0 或更高版本");
        }
        return 0;
    }
}

int can_macos_ocr_bgra(const uint8_t *bgra, uint32_t width, uint32_t height,
                       CanOcrBox **out_boxes, size_t *out_count, char **out_err) {
    if (!bgra || width == 0 || height == 0) {
        if (out_err) *out_err = dup_nsstring(@"无效的图像区域");
        return 0;
    }
    size_t total = (size_t)width * (size_t)height * 4;
    CFDataRef data = CFDataCreate(kCFAllocatorDefault, bgra, (CFIndex)total);
    if (!data) {
        if (out_err) *out_err = dup_nsstring(@"分配图像缓冲失败");
        return 0;
    }
    CGDataProviderRef provider = CGDataProviderCreateWithCFData(data);
    CFRelease(data);
    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    CGBitmapInfo info = (CGBitmapInfo)kCGBitmapByteOrder32Little |
                        (CGBitmapInfo)kCGImageAlphaPremultipliedFirst;
    CGImageRef img = CGImageCreate(width, height, 8, 32, (size_t)width * 4, cs, info, provider,
                                   NULL, false, kCGRenderingIntentDefault);
    CGColorSpaceRelease(cs);
    CGDataProviderRelease(provider);
    if (!img) {
        if (out_err) *out_err = dup_nsstring(@"创建 OCR 图像失败");
        return 0;
    }

    @autoreleasepool {
        VNRecognizeTextRequest *req = [[VNRecognizeTextRequest alloc] init];
        req.recognitionLevel = VNRequestTextRecognitionLevelAccurate;
        req.usesLanguageCorrection = YES;
        if (@available(macOS 13.0, *)) {
            req.automaticallyDetectsLanguage = YES;
        }
        req.recognitionLanguages = @[ @"zh-Hans", @"zh-Hant", @"en-US", @"ja-JP", @"ko-KR" ];

        VNImageRequestHandler *handler = [[VNImageRequestHandler alloc] initWithCGImage:img
                                                                                options:@{}];
        NSError *err = nil;
        BOOL ok = [handler performRequests:@[ req ] error:&err];
        CGImageRelease(img);
        if (!ok) {
            if (out_err) {
                *out_err = dup_nsstring([NSString
                    stringWithFormat:@"Vision OCR 识别失败：%@",
                                     err.localizedDescription ?: @"未知错误"]);
            }
            return 0;
        }

        NSArray<VNRecognizedTextObservation *> *results = req.results;
        NSMutableArray<VNRecognizedTextObservation *> *valid = [NSMutableArray array];
        for (VNRecognizedTextObservation *obs in results) {
            VNRecognizedText *top = [obs topCandidates:1].firstObject;
            NSString *txt =
                [top.string stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
            if (txt.length > 0) {
                [valid addObject:obs];
            }
        }
        if (valid.count == 0) {
            if (out_err) {
                *out_err = dup_nsstring(@"未在框选区域识别到清晰文字，请尝试框选更大的文字区域");
            }
            return 0;
        }

        CanOcrBox *boxes = (CanOcrBox *)calloc(valid.count, sizeof(CanOcrBox));
        if (!boxes) {
            if (out_err) *out_err = dup_nsstring(@"分配 OCR 结果内存失败");
            return 0;
        }
        for (NSUInteger i = 0; i < valid.count; i++) {
            VNRecognizedTextObservation *obs = valid[i];
            VNRecognizedText *top = [obs topCandidates:1].firstObject;
            NSString *txt =
                [top.string stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
            CGRect b = obs.boundingBox;
            double x = fmax(0.0, fmin(1.0, b.origin.x));
            double y = fmax(0.0, fmin(1.0, 1.0 - b.origin.y - b.size.height));
            double w = fmax(0.02, fmin(1.0, b.size.width));
            double h = fmax(0.02, fmin(1.0, b.size.height));
            boxes[i].text = dup_nsstring(txt);
            boxes[i].x = x;
            boxes[i].y = y;
            boxes[i].w = w;
            boxes[i].h = h;
        }
        *out_boxes = boxes;
        *out_count = (size_t)valid.count;
        return 1;
    }
}

void can_macos_ocr_free_capture(uint8_t *bgra) {
    if (bgra) free(bgra);
}

void can_macos_ocr_free_boxes(CanOcrBox *boxes, size_t count) {
    if (!boxes) return;
    for (size_t i = 0; i < count; i++) {
        if (boxes[i].text) free(boxes[i].text);
    }
    free(boxes);
}

void can_macos_ocr_free_str(char *s) {
    if (s) free(s);
}
