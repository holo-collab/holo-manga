// Save a page image bytes buffer into the system Photos library (add-only permission).
#import <UIKit/UIKit.h>
#import <Photos/Photos.h>

typedef void (*hsi_done_cb)(void *ctx, int ok, const char *err);

static void hsi_finish(void *ctx, hsi_done_cb done, BOOL ok, NSString *msg) {
    if (done) {
        done(ctx, ok ? 1 : 0, ok ? NULL : (msg ? msg.UTF8String : "Photos save failed"));
    }
}

static void hsi_commit_data(NSData *data, NSString *filename, void *ctx, hsi_done_cb done) {
    [[PHPhotoLibrary sharedPhotoLibrary] performChanges:^{
        PHAssetCreationRequest *req = [PHAssetCreationRequest creationRequestForAsset];
        PHAssetResourceCreationOptions *opts = [PHAssetResourceCreationOptions new];
        if (filename.length > 0) {
            opts.originalFilename = filename;
        }
        [req addResourceWithType:PHAssetResourceTypePhoto data:data options:opts];
    } completionHandler:^(BOOL success, NSError *error) {
        if (success) {
            hsi_finish(ctx, done, YES, nil);
            return;
        }
        UIImage *img = [UIImage imageWithData:data];
        if (!img) {
            hsi_finish(ctx, done, NO, error.localizedDescription ?: @"Unsupported image format");
            return;
        }
        [[PHPhotoLibrary sharedPhotoLibrary] performChanges:^{
            [PHAssetChangeRequest creationRequestForAssetFromImage:img];
        } completionHandler:^(BOOL ok2, NSError *err2) {
            hsi_finish(ctx, done, ok2, err2.localizedDescription ?: error.localizedDescription);
        }];
    }];
}

void hsi_save_photo(const unsigned char *bytes, size_t len, const char *filename, void *ctx, hsi_done_cb done) {
    if (!bytes || len == 0) {
        hsi_finish(ctx, done, NO, @"Empty image data");
        return;
    }
    NSData *data = [NSData dataWithBytes:bytes length:len];
    NSString *name = filename ? [NSString stringWithUTF8String:filename] : @"page.png";
    [PHPhotoLibrary requestAuthorizationForAccessLevel:PHAccessLevelAddOnly handler:^(PHAuthorizationStatus status) {
        BOOL allowed = (status == PHAuthorizationStatusAuthorized || status == PHAuthorizationStatusLimited);
        if (!allowed) {
            hsi_finish(ctx, done, NO, @"Photo library permission denied");
            return;
        }
        hsi_commit_data(data, name, ctx, done);
    }];
}
