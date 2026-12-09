#import <AVFoundation/AVFoundation.h>
#import <CoreAudio/CoreAudio.h>
#import <CoreMedia/CoreMedia.h>
#import <Foundation/Foundation.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>

typedef void (*CanAudioPcmCallback)(const float *samples, size_t frame_count,
                                    uint32_t sample_rate, void *ctx);
typedef void (*CanAudioErrorCallback)(const char *err_utf8, void *ctx);

@interface CanMacAudioSession : NSObject <SCStreamOutput, SCStreamDelegate>
@property(nonatomic, assign) CanAudioPcmCallback onPcm;
@property(nonatomic, assign) CanAudioErrorCallback onErr;
@property(nonatomic, assign) void *ctx;
@property(nonatomic, assign) BOOL isMic;
@property(nonatomic, strong) SCStream *scStream API_AVAILABLE(macos(12.3));
@property(nonatomic, strong) AVAudioEngine *audioEngine;
@property(nonatomic, strong) dispatch_queue_t audioQueue;
@property(nonatomic, strong) dispatch_queue_t videoDropQueue;
@end

@implementation CanMacAudioSession {
    atomic_bool _stopped;
    atomic_bool _receivedAudioFrame;
}

- (instancetype)initWithIsMic:(BOOL)isMic
                        onPcm:(CanAudioPcmCallback)onPcm
                        onErr:(CanAudioErrorCallback)onErr
                          ctx:(void *)ctx {
    self = [super init];
    if (self) {
        _isMic = isMic;
        _onPcm = onPcm;
        _onErr = onErr;
        _ctx = ctx;
        atomic_init(&_stopped, false);
        atomic_init(&_receivedAudioFrame, false);
        _audioQueue = dispatch_queue_create("app.can.translate.audio", DISPATCH_QUEUE_SERIAL);
        _videoDropQueue = dispatch_queue_create("app.can.translate.video_drop", DISPATCH_QUEUE_SERIAL);
    }
    return self;
}

- (void)emitError:(NSString *)msg {
    if (atomic_load(&_stopped)) {
        return;
    }
    if (self.onErr) {
        const char *utf8 = msg.UTF8String ?: "未知音频采集错误";
        self.onErr(utf8, self.ctx);
    }
}

- (void)emitMonoFloat:(const float *)samples
           frameCount:(size_t)frameCount
           sampleRate:(uint32_t)sampleRate {
    if (atomic_load(&_stopped) || frameCount == 0 || !samples) {
        return;
    }
    if (self.onPcm) {
        self.onPcm(samples, frameCount, sampleRate, self.ctx);
    }
}

- (void)start {
    if (self.isMic) {
        [self startMic];
    } else {
        [self startScreenCaptureAudio];
    }
}

- (void)startMic {
    AVAuthorizationStatus status = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio];
    if (status == AVAuthorizationStatusDenied || status == AVAuthorizationStatusRestricted) {
        [self emitError:@"请在「系统设置 → 隐私与安全性 → 麦克风」中允许 CAN TRANSLATE 访问麦克风（若已开启但仍无效，请先移除再重新添加）"];
        return;
    }
    if (status == AVAuthorizationStatusNotDetermined) {
        [AVCaptureDevice requestAccessForMediaType:AVMediaTypeAudio
                                 completionHandler:^(BOOL granted) {
                                     if (!granted) {
                                         [self emitError:@"未获得麦克风权限，无法启动同声传译"];
                                         return;
                                     }
                                     dispatch_async(dispatch_get_main_queue(), ^{
                                         if (!atomic_load(&self->_stopped)) {
                                             [self startAudioEngineMic];
                                         }
                                     });
                                 }];
        return;
    }
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!atomic_load(&self->_stopped)) {
            [self startAudioEngineMic];
        }
    });
}

- (void)startAudioEngineMic {
    if (atomic_load(&_stopped)) {
        return;
    }
    AVAudioEngine *engine = [[AVAudioEngine alloc] init];
    AVAudioInputNode *input = engine.inputNode;
    AVAudioFormat *fmt = [input outputFormatForBus:0];
    if (!fmt || fmt.sampleRate <= 0 || fmt.channelCount == 0) {
        fmt = [input inputFormatForBus:0];
    }
    if (!fmt || fmt.sampleRate <= 0 || fmt.channelCount == 0) {
        [self emitError:@"未检测到可用的麦克风输入设备"];
        return;
    }
    uint32_t sampleRate = (uint32_t)fmt.sampleRate;
    __weak CanMacAudioSession *weakSelf = self;
    [input installTapOnBus:0
                bufferSize:1024
                    format:fmt
                     block:^(AVAudioPCMBuffer *buffer, AVAudioTime *when) {
                         (void)when;
                         CanMacAudioSession *strongSelf = weakSelf;
                         if (!strongSelf || atomic_load(&strongSelf->_stopped)) {
                             return;
                         }
                         AVAudioFrameCount frames = buffer.frameLength;
                         AVAudioChannelCount channels = buffer.format.channelCount;
                         if (frames == 0 || channels == 0) {
                             return;
                         }
                         float *mono = (float *)malloc(sizeof(float) * frames);
                         if (!mono) {
                             return;
                         }
                         if (buffer.floatChannelData) {
                             for (AVAudioFrameCount f = 0; f < frames; f++) {
                                 float sum = 0.0f;
                                 for (AVAudioChannelCount c = 0; c < channels; c++) {
                                     sum += buffer.floatChannelData[c][f];
                                 }
                                 mono[f] = sum / (float)channels;
                             }
                         } else if (buffer.int16ChannelData) {
                             for (AVAudioFrameCount f = 0; f < frames; f++) {
                                 float sum = 0.0f;
                                 for (AVAudioChannelCount c = 0; c < channels; c++) {
                                     sum += (float)buffer.int16ChannelData[c][f] / 32768.0f;
                                 }
                                 mono[f] = sum / (float)channels;
                             }
                         } else {
                             memset(mono, 0, sizeof(float) * frames);
                         }
                         [strongSelf emitMonoFloat:mono frameCount:frames sampleRate:sampleRate];
                         free(mono);
                     }];

    [engine prepare];
    NSError *err = nil;
    if (![engine startAndReturnError:&err]) {
        [input removeTapOnBus:0];
        [self emitError:[NSString stringWithFormat:@"启动麦克风采集失败：%@",
                                                   err.localizedDescription ?: @"未知错误"]];
        return;
    }
    self.audioEngine = engine;
}

- (void)startScreenCaptureAudio {
    if (@available(macOS 13.0, *)) {
        [SCShareableContent
            getShareableContentExcludingDesktopWindows:YES
                                   onScreenWindowsOnly:NO
                                     completionHandler:^(SCShareableContent *content,
                                                         NSError *error) {
                                         if (atomic_load(&self->_stopped)) {
                                             return;
                                         }
                                         if (error) {
                                             NSString *desc = error.localizedDescription ?: @"未知错误";
                                             [self emitError:
                                                       [NSString stringWithFormat:
                                                                     @"无法获取系统音频（若「系统设置 → 隐私与安全性 → 录屏与系统录音」中已开启仍报错，请先选中 CAN TRANSLATE 点「-」移除后重新勾选）：%@",
                                                                     desc]];
                                             return;
                                         }
                                         SCDisplay *display = content.displays.firstObject;
                                         if (!display) {
                                             [self emitError:@"未找到可用的显示器音频上下文"];
                                             return;
                                         }
                                         SCContentFilter *filter = [[SCContentFilter alloc]
                                             initWithDisplay:display
                                            excludingWindows:@[]];
                                         SCStreamConfiguration *cfg =
                                             [[SCStreamConfiguration alloc] init];
                                         cfg.capturesAudio = YES;
                                         cfg.excludesCurrentProcessAudio = YES;
                                         cfg.sampleRate = 48000;
                                         cfg.channelCount = 2;
                                         cfg.width = 2;
                                         cfg.height = 2;
                                         cfg.minimumFrameInterval = CMTimeMake(1, 1);

                                         SCStream *stream = [[SCStream alloc] initWithFilter:filter
                                                                               configuration:cfg
                                                                                    delegate:self];
                                         NSError *addScreenErr = nil;
                                         [stream addStreamOutput:self
                                                            type:SCStreamOutputTypeScreen
                                              sampleHandlerQueue:self.videoDropQueue
                                                           error:&addScreenErr];
                                         NSError *addErr = nil;
                                         if (![stream addStreamOutput:self
                                                                 type:SCStreamOutputTypeAudio
                                                   sampleHandlerQueue:self.audioQueue
                                                                error:&addErr]) {
                                             [self emitError:
                                                       [NSString stringWithFormat:
                                                                     @"添加 ScreenCaptureKit 音频输出失败：%@",
                                                                     addErr.localizedDescription ?: @"未知错误"]];
                                             return;
                                         }
                                         self.scStream = stream;
                                         [stream startCaptureWithCompletionHandler:^(NSError *startErr) {
                                             if (atomic_load(&self->_stopped)) {
                                                 return;
                                             }
                                             if (startErr) {
                                                 [self emitError:
                                                           [NSString stringWithFormat:
                                                                         @"启动系统内录失败（若已开启「录屏与系统录音」仍失败，请移除旧授权后重新添加）：%@",
                                                                         startErr.localizedDescription ?: @"未知错误"]];
                                             }
                                         }];
                                     }];
    } else {
        [self emitError:@"系统内录需要 macOS 13.0 或更高版本（当前可切换为麦克风收音）"];
    }
}

- (void)stream:(SCStream *)stream
    didOutputSampleBuffer:(CMSampleBufferRef)sampleBuffer
                   ofType:(SCStreamOutputType)type API_AVAILABLE(macos(13.0)) {
    (void)stream;
    if (atomic_load(&_stopped) || type != SCStreamOutputTypeAudio) {
        return;
    }
    if (!CMSampleBufferDataIsReady(sampleBuffer)) {
        return;
    }

    CMFormatDescriptionRef fmtDesc = CMSampleBufferGetFormatDescription(sampleBuffer);
    const AudioStreamBasicDescription *asbd =
        fmtDesc ? CMAudioFormatDescriptionGetStreamBasicDescription(fmtDesc) : NULL;
    if (!asbd || asbd->mSampleRate <= 0 || asbd->mChannelsPerFrame == 0) {
        return;
    }

    CMItemCount frameCount = CMSampleBufferGetNumSamples(sampleBuffer);
    if (frameCount <= 0) {
        return;
    }

    size_t bufferListSizeNeeded = 0;
    OSStatus status = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
        sampleBuffer, &bufferListSizeNeeded, NULL, 0, NULL, NULL, 0, NULL);
    if (status != noErr || bufferListSizeNeeded == 0) {
        return;
    }

    AudioBufferList *abl = (AudioBufferList *)malloc(bufferListSizeNeeded);
    if (!abl) {
        return;
    }
    CMBlockBufferRef blockBuffer = NULL;
    status = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
        sampleBuffer, NULL, abl, bufferListSizeNeeded, NULL, NULL,
        kCMSampleBufferFlag_AudioBufferList_Assure16ByteAlignment, &blockBuffer);
    if (status != noErr) {
        free(abl);
        if (blockBuffer) CFRelease(blockBuffer);
        return;
    }

    size_t frames = (size_t)frameCount;
    float *mono = (float *)calloc(frames, sizeof(float));
    if (mono) {
        BOOL isFloat = (asbd->mFormatFlags & kAudioFormatFlagIsFloat) != 0;
        BOOL isNonInterleaved = (asbd->mFormatFlags & kAudioFormatFlagIsNonInterleaved) != 0;
        uint32_t bits = asbd->mBitsPerChannel;
        uint32_t channels = asbd->mChannelsPerFrame;

        if (isFloat && bits == 32) {
            if (isNonInterleaved && abl->mNumberBuffers >= channels) {
                for (size_t f = 0; f < frames; f++) {
                    float sum = 0.0f;
                    for (uint32_t c = 0; c < channels; c++) {
                        const float *chData = (const float *)abl->mBuffers[c].mData;
                        if (chData && f * sizeof(float) < abl->mBuffers[c].mDataByteSize) {
                            sum += chData[f];
                        }
                    }
                    mono[f] = sum / (float)channels;
                }
            } else if (abl->mNumberBuffers >= 1 && abl->mBuffers[0].mData) {
                const float *interleaved = (const float *)abl->mBuffers[0].mData;
                size_t maxFrames = abl->mBuffers[0].mDataByteSize / (sizeof(float) * channels);
                size_t usable = frames < maxFrames ? frames : maxFrames;
                for (size_t f = 0; f < usable; f++) {
                    float sum = 0.0f;
                    for (uint32_t c = 0; c < channels; c++) {
                        sum += interleaved[f * channels + c];
                    }
                    mono[f] = sum / (float)channels;
                }
                frames = usable;
            }
        } else if (!isFloat && bits == 32) {
            if (isNonInterleaved && abl->mNumberBuffers >= channels) {
                for (size_t f = 0; f < frames; f++) {
                    float sum = 0.0f;
                    for (uint32_t c = 0; c < channels; c++) {
                        const int32_t *chData = (const int32_t *)abl->mBuffers[c].mData;
                        if (chData && f * sizeof(int32_t) < abl->mBuffers[c].mDataByteSize) {
                            sum += (float)chData[f] / 2147483648.0f;
                        }
                    }
                    mono[f] = sum / (float)channels;
                }
            } else if (abl->mNumberBuffers >= 1 && abl->mBuffers[0].mData) {
                const int32_t *interleaved = (const int32_t *)abl->mBuffers[0].mData;
                size_t maxFrames = abl->mBuffers[0].mDataByteSize / (sizeof(int32_t) * channels);
                size_t usable = frames < maxFrames ? frames : maxFrames;
                for (size_t f = 0; f < usable; f++) {
                    float sum = 0.0f;
                    for (uint32_t c = 0; c < channels; c++) {
                        sum += (float)interleaved[f * channels + c] / 2147483648.0f;
                    }
                    mono[f] = sum / (float)channels;
                }
                frames = usable;
            }
        } else if (!isFloat && bits == 16) {
            if (isNonInterleaved && abl->mNumberBuffers >= channels) {
                for (size_t f = 0; f < frames; f++) {
                    float sum = 0.0f;
                    for (uint32_t c = 0; c < channels; c++) {
                        const int16_t *chData = (const int16_t *)abl->mBuffers[c].mData;
                        if (chData && f * sizeof(int16_t) < abl->mBuffers[c].mDataByteSize) {
                            sum += (float)chData[f] / 32768.0f;
                        }
                    }
                    mono[f] = sum / (float)channels;
                }
            } else if (abl->mNumberBuffers >= 1 && abl->mBuffers[0].mData) {
                const int16_t *interleaved = (const int16_t *)abl->mBuffers[0].mData;
                size_t maxFrames = abl->mBuffers[0].mDataByteSize / (sizeof(int16_t) * channels);
                size_t usable = frames < maxFrames ? frames : maxFrames;
                for (size_t f = 0; f < usable; f++) {
                    float sum = 0.0f;
                    for (uint32_t c = 0; c < channels; c++) {
                        sum += (float)interleaved[f * channels + c] / 32768.0f;
                    }
                    mono[f] = sum / (float)channels;
                }
                frames = usable;
            }
        }

        [self emitMonoFloat:mono frameCount:frames sampleRate:(uint32_t)asbd->mSampleRate];
        free(mono);
    }

    if (blockBuffer) {
        CFRelease(blockBuffer);
    }
    free(abl);
}

- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error API_AVAILABLE(macos(13.0)) {
    (void)stream;
    if (!atomic_load(&_stopped) && error) {
        [self emitError:[NSString stringWithFormat:@"系统内录已中断：%@",
                                                   error.localizedDescription ?: @"未知错误"]];
    }
}

- (void)stop {
    atomic_store(&_stopped, true);
    if (self.audioEngine) {
        AVAudioEngine *engine = self.audioEngine;
        self.audioEngine = nil;
        dispatch_async(dispatch_get_main_queue(), ^{
            [engine.inputNode removeTapOnBus:0];
            [engine stop];
        });
    }
    if (@available(macOS 13.0, *)) {
        if (self.scStream) {
            [self.scStream stopCaptureWithCompletionHandler:^(NSError *err) {
                (void)err;
            }];
            self.scStream = nil;
        }
    }
}

@end

void *can_macos_audio_start(int is_mic, CanAudioPcmCallback on_pcm, CanAudioErrorCallback on_err,
                            void *ctx) {
    CanMacAudioSession *session =
        [[CanMacAudioSession alloc] initWithIsMic:(is_mic != 0)
                                            onPcm:on_pcm
                                            onErr:on_err
                                              ctx:ctx];
    [session start];
    return (__bridge_retained void *)session;
}

void can_macos_audio_stop(void *handle) {
    if (!handle) {
        return;
    }
    CanMacAudioSession *session = (__bridge_transfer CanMacAudioSession *)handle;
    [session stop];
}
