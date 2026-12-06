#include <cerrno>
#include <csignal>
#include <cstdio>
#include <cstring>
#include <fstream>
#include <memory>
#include <stdexcept>
#include <poll.h>
#include <sys/ioctl.h>

#include "v4l2-drm.h"
#include "thead.h"
#include <nncase/runtime/interpreter.h>
#include <nncase/runtime/host_buffer.h>
#include <nncase/runtime/util.h>
#include <nncase/functional/ai2d/ai2d_builder.h>

using namespace nncase;
using namespace nncase::runtime;
using namespace nncase::F::k230;

extern "C" int kd_mpi_mmz_deinit();

struct Info {
    uint32_t screen_width, screen_height, model_width, model_height, candidates;
};

static volatile std::sig_atomic_t interrupted;
static void halt(int) { interrupted = 1; }

struct Camera {
    v4l2_drm_context context{};
    bool ready = false;
    size_t frame_size = 0;

    void open(unsigned video, unsigned width, unsigned height);
    int capture(uint8_t *pixels, size_t size);
    ~Camera() {
        if (ready)
            v4l2_drm_stop(&context);
    }
};

struct DisplayOutput {
    struct display *screen = nullptr;
    struct display_buffer *pages[2]{};
    unsigned page = 0;

    void open(unsigned card);
    int present(const uint32_t *pixels, size_t count);
    ~DisplayOutput() {
        if (screen)
            display_exit(screen);
    }
};

struct Device {
    DisplayOutput output;
    Camera camera;
    interpreter model;
    runtime_tensor camera_tensor, input_tensor, output_tensor;
    std::unique_ptr<ai2d_builder> resize;
    size_t capture_size = 0, output_count = 0;
};

template <typename T> static T checked(nncase::result<T> value, const char *stage) {
    if (!value.is_ok())
        throw std::runtime_error(std::string(stage) + ": " + value.unwrap_err().message());
    return std::move(value).unwrap();
}

static void checked(nncase::result<void> value, const char *stage) {
    if (!value.is_ok())
        throw std::runtime_error(std::string(stage) + ": " + value.unwrap_err().message());
}

extern "C" Device *k230_open(const char *path, unsigned video, unsigned card,
                             unsigned width, unsigned height, unsigned live, Info *info) {
    try {
        auto device = std::make_unique<Device>();
        auto &model = device->model;
        std::ifstream input(path, std::ios::binary);
        if (!input)
            throw std::runtime_error("cannot open kmodel");
        checked(model.load_model(input), "load kmodel");
        if (model.inputs_size() != 1 || model.outputs_size() == 0)
            throw std::runtime_error("expected one input and at least one output");
        auto in = model.input_shape(0);
        auto out = model.output_shape(0);
        const auto in_type = model.input_desc(0).datatype;
        const auto out_type = model.output_desc(0).datatype;
        if (in_type != dt_uint8 || in.size() != 4 || in[0] != 1 || in[1] != 3 ||
            in[2] != in[3] || (in[2] != 320 && in[2] != 640) ||
            out_type != dt_float32 || out.size() != 3 || out[0] != 1 || out[1] != 84 ||
            (out[2] != 2100 && out[2] != 8400))
            throw std::runtime_error("expected SDK YOLOv8n u8 [1,3,S,S], f32 [1,84,N]");
        device->capture_size = size_t(width) * height * 3;
        device->output_count = out[1] * out[2];
        dims_t from{1, 3, height, width}, to(in.begin(), in.end());
        device->camera_tensor = checked(hrt::create(dt_uint8, from, hrt::pool_shared), "camera tensor");
        device->input_tensor = checked(hrt::create(in_type, to, hrt::pool_shared), "input tensor");
        device->output_tensor = checked(hrt::create(out_type, out, hrt::pool_shared), "output tensor");
        checked(model.input_tensor(0, device->input_tensor), "bind input");
        checked(model.output_tensor(0, device->output_tensor), "bind output");
        // The SDK v2.10 model can expose auxiliary outputs. Match AIBase
        // by allocating every output while decoding the first tensor only.
        for (size_t i = 1; i < model.outputs_size(); ++i) {
            auto tensor = checked(
                hrt::create(model.output_desc(i).datatype, model.output_shape(i), hrt::pool_shared),
                "auxiliary output tensor");
            checked(model.output_tensor(i, tensor), "bind auxiliary output");
        }
        ai2d_datatype_t format{ai2d_format::NCHW_FMT, ai2d_format::NCHW_FMT, in_type, in_type};
        ai2d_crop_param_t crop{false, 0, 0, 0, 0};
        ai2d_shift_param_t shift{false, 0};
        ai2d_pad_param_t pad{false, {{0, 0}, {0, 0}, {0, 0}, {0, 0}}, ai2d_pad_mode::constant, {114, 114, 114}};
        ai2d_resize_param_t scale{true, ai2d_interp_method::tf_bilinear, ai2d_interp_mode::half_pixel};
        ai2d_affine_param_t affine{false, ai2d_interp_method::cv2_bilinear, 0, 0, 127, 1, {}};
        device->resize = std::make_unique<ai2d_builder>(from, to, format, crop, shift, pad, scale, affine);
        checked(device->resize->build_schedule(), "build AI2D resize schedule");

        *info = {0, 0, uint32_t(in[3]), uint32_t(in[2]), uint32_t(out[2])};
        if (!live)
            return device.release();

        device->output.open(card);
        device->camera.open(video, width, height);
        info->screen_width = device->output.screen->width;
        info->screen_height = device->output.screen->height;
        interrupted = 0;
        std::signal(SIGINT, halt);
        std::signal(SIGTERM, halt);
        return device.release();
    } catch (const std::exception &error) {
        std::fprintf(stderr, "%s\n", error.what());
        shrink_memory_pool();
        kd_mpi_mmz_deinit();
        return nullptr;
    }
}

void Camera::open(unsigned video, unsigned width, unsigned height) {
    auto &camera = context;
    frame_size = size_t(width) * height * 3;
    v4l2_drm_default_context(&camera);
    camera.device = video;
    camera.width = width;
    camera.height = height;
    camera.display = false;
    camera.buffer_num = 3;
    camera.video_format = v4l2_fourcc('B', 'G', '3', 'P');
    if (v4l2_drm_setup(&camera, 1, nullptr))
        throw std::runtime_error("V4L2 setup (check isp_media_server and video number)");
    ready = true;
    v4l2_format format_now{};
    format_now.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
    if (ioctl(camera.video_fd, VIDIOC_G_FMT, &format_now) < 0 ||
        format_now.fmt.pix.width != width || format_now.fmt.pix.height != height ||
        format_now.fmt.pix.pixelformat != camera.video_format ||
        format_now.fmt.pix.sizeimage < frame_size)
        throw std::runtime_error("ISP did not negotiate the requested BG3P format");
    const unsigned stride = format_now.fmt.pix.bytesperline;
    if (stride != 0 && stride != width && stride != width * 3)
        throw std::runtime_error("padded BG3P rows are unsupported");
    if (v4l2_drm_start(&camera))
        throw std::runtime_error("V4L2 stream-on");
}

void DisplayOutput::open(unsigned card) {
    screen = display_init(card);
    if (!screen)
        throw std::runtime_error("DRM display_init");
    auto *plane = display_get_plane(screen, DRM_FORMAT_ARGB8888);
    if (!plane)
        throw std::runtime_error("no free ARGB8888 DRM plane");
    for (auto &page : pages) {
        page = display_allocate_buffer(plane, screen->width, screen->height);
        if (!page || !page->map)
            throw std::runtime_error("DRM buffer allocation");
    }
}

int Camera::capture(uint8_t *pixels, size_t size) {
    if (size != frame_size)
        return -EINVAL;
    auto &camera = context;
    pollfd waiter{camera.video_fd, POLLIN, 0};
    int ready = poll(&waiter, 1, 1000);
    if (ready == 0 || (ready < 0 && errno == EINTR))
        return 1;
    if (ready < 0)
        return -errno;
    if (!(waiter.revents & POLLIN))
        return -EIO;
    v4l2_buffer frame{};
    frame.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
    frame.memory = V4L2_MEMORY_MMAP;
    if (ioctl(camera.video_fd, VIDIOC_DQBUF, &frame) < 0)
        return errno == EAGAIN || errno == EINTR ? 1 : -errno;
    int result = -EIO;
    if (frame.index < camera.buffer_num && frame.bytesused >= size &&
        frame.length >= size && !(frame.flags & V4L2_BUF_FLAG_ERROR)) {
        std::memcpy(pixels, camera.buffers[frame.index].mmap, size);
        result = 0;
    }
    return ioctl(camera.video_fd, VIDIOC_QBUF, &frame) < 0 ? -errno : result;
}

extern "C" int k230_capture(Device *device, uint8_t *pixels, size_t size) {
    return device->camera.capture(pixels, size);
}

extern "C" Camera *k230_camera_open(unsigned video, unsigned width, unsigned height) {
    try {
        auto camera = std::make_unique<Camera>();
        camera->open(video, width, height);
        return camera.release();
    } catch (const std::exception &error) {
        std::fprintf(stderr, "%s\n", error.what());
        return nullptr;
    }
}

extern "C" int k230_camera_read(Camera *camera, uint8_t *pixels, size_t size) {
    return camera->capture(pixels, size);
}

extern "C" void k230_camera_close(Camera *camera) { delete camera; }

extern "C" int k230_infer(Device *device, const uint8_t *pixels, size_t length,
                          float *tensor, size_t count) {
    if (length != device->capture_size || count != device->output_count)
        return -EINVAL;
    try {
        {
            auto map = checked(hrt::map(device->camera_tensor, map_access_::map_write), "map camera tensor");
            auto buffer = map.buffer();
            if (buffer.size() < length)
                throw std::runtime_error("short input mapping");
            std::memcpy(buffer.data(), pixels, length);
        }
        checked(hrt::sync(device->camera_tensor, sync_op_t::sync_write_back, true), "sync camera tensor");
        checked(device->resize->invoke(device->camera_tensor, device->input_tensor), "AI2D resize");
        checked(device->model.run(), "KPU inference");
        auto output = checked(device->model.output_tensor(0), "get KPU output");
        auto host = checked(output.impl()->to_host(), "copy KPU output");
        auto buffer = checked(host->buffer().as_host(), "get host buffer");
        auto map = checked(buffer.map(map_access_::map_read), "map KPU output");
        if (map.buffer().size() < count * sizeof(float))
            throw std::runtime_error("short output mapping");
        std::memcpy(tensor, map.buffer().data(), count * sizeof(float));
        return 0;
    } catch (const std::exception &error) {
        std::fprintf(stderr, "%s\n", error.what());
        return -EIO;
    }
}

static int commit_page(struct display_buffer *page) {
    auto *screen = page->plane->display;
    thead_csi_dcache_clean_invalid_range(page->map, page->size);
    if (display_commit_buffer(page, 0, 0))
        return -EIO;
    pollfd waiter{screen->fd, POLLIN, 0};
    int ready = poll(&waiter, 1, 2000);
    if (ready < 0 && errno == EINTR && interrupted)
        return 0;
    if (ready <= 0 || !(waiter.revents & POLLIN))
        return -ETIMEDOUT;
    display_wait_vsync(screen);
    return 0;
}

int DisplayOutput::present(const uint32_t *pixels, size_t count) {
    auto *buffer = pages[page];
    const size_t row = size_t(buffer->width) * sizeof(uint32_t);
    if (count != size_t(buffer->width) * buffer->height || buffer->stride < row ||
        buffer->size < size_t(buffer->stride) * buffer->height)
        return -EINVAL;
    for (size_t y = 0; y < buffer->height; ++y)
        std::memcpy(static_cast<uint8_t *>(buffer->map) + y * buffer->stride, pixels + y * buffer->width, row);
    int status = commit_page(buffer);
    if (status == 0)
        page ^= 1;
    return status;
}

extern "C" int k230_present(Device *device, const uint32_t *pixels, size_t count) {
    return device->output.present(pixels, count);
}

extern "C" int k230_interrupted() { return interrupted; }

extern "C" void k230_close(Device *device) {
    delete device;
    shrink_memory_pool();
    kd_mpi_mmz_deinit();
}

struct VoInfo {
    uint8_t *buffer;
    size_t len;
    uint32_t stride, width, height;
};

struct VoDevice {
    struct display *screen = nullptr;
    struct display_buffer *page = nullptr;
    ~VoDevice() {
        if (screen)
            display_exit(screen);
    }
};

extern "C" VoDevice *k230_vo_open(unsigned card, VoInfo *info) {
    try {
        auto device = std::make_unique<VoDevice>();
        device->screen = display_init(card);
        if (!device->screen)
            throw std::runtime_error("DRM display_init");
        if (device->screen->conn->connector_type != DRM_MODE_CONNECTOR_DSI)
            return device.release();
        auto *plane = display_get_plane(device->screen, DRM_FORMAT_NV12);
        if (!plane)
            throw std::runtime_error("no free NV12 DRM plane");
        device->page = display_allocate_buffer(plane, device->screen->width, device->screen->height);
        if (!device->page || !device->page->map)
            throw std::runtime_error("NV12 framebuffer allocation");
        auto *page = device->page;
        *info = {static_cast<uint8_t *>(page->map), page->size, page->stride, page->width, page->height};
        return device.release();
    } catch (const std::exception &error) {
        std::fprintf(stderr, "%s\n", error.what());
        return nullptr;
    }
}

extern "C" int k230_vo_present(VoDevice *device) { return commit_page(device->page); }
extern "C" void k230_vo_close(VoDevice *device) { delete device; }
