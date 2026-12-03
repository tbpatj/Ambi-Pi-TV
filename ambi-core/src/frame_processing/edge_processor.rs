use crate::frame_processing::edge_type::EdgeType;
use crate::frame_processing::processor_params::ProcessorParams;
use crate::utils::buffer_reader::BufferReader;
use crate::utils::{self, Vec2};
use image::Rgb;

pub struct EdgeProcessor {
    edge: EdgeType,
}

impl EdgeProcessor {
    pub fn new(edge: &EdgeType) -> Self {
        Self { edge: edge.clone() }
    }

    fn get_iterations(&self, p: &ProcessorParams) -> i32 {
        match self.edge {
            EdgeType::Top | EdgeType::Bottom => p.iterations.x,
            EdgeType::Left | EdgeType::Right => p.iterations.y,
        }
    }

    /// Top-left corners of the first and last sample box on this edge.
    ///
    /// Boxes sit flush against the picture area (the frame minus any
    /// aspect-ratio bars, inset by `padding`) on every side, so the four edges
    /// are symmetric: the first box starts at `inset + padding` and the last
    /// box ends at `size - inset - padding`. Pixels outside are never read.
    fn get_start_and_end(&self, size: Vec2<i32>, p: &ProcessorParams) -> (Vec2<i32>, Vec2<i32>) {
        let inset = p.picture_inset(size) + p.padding;
        let start_p = inset;
        let end_p = size - inset - p.sample_size;
        match self.edge {
            EdgeType::Top => (
                Vec2::new(start_p.x, start_p.y),
                Vec2::new(end_p.x, start_p.y),
            ),
            EdgeType::Bottom => (Vec2::new(start_p.x, end_p.y), Vec2::new(end_p.x, end_p.y)),
            EdgeType::Left => (
                Vec2::new(start_p.x, start_p.y),
                Vec2::new(start_p.x, end_p.y),
            ),
            EdgeType::Right => (Vec2::new(end_p.x, start_p.y), Vec2::new(end_p.x, end_p.y)),
        }
    }

    pub fn process(&self, frame: &BufferReader, p: &ProcessorParams) -> Vec<Rgb<u8>> {
        let scaled;
        let p = if frame.scale() > 1 {
            scaled = p.downscaled(frame.scale());
            &scaled
        } else {
            p
        };
        let size = Vec2::new(frame.width() as i32, frame.height() as i32);
        let (start, end) = self.get_start_and_end(size, p);
        let iterations = self.get_iterations(p).max(0);

        // Spread `iterations` boxes evenly so the first lands on `start` and the
        // last lands on `end` (divide by n - 1). A single box sits mid-edge.
        let (mut cursor, step): (Vec2<f64>, Vec2<f64>) = if iterations > 1 {
            let n = (iterations - 1) as f64;
            (
                Vec2::new(start.x as f64, start.y as f64),
                Vec2::new((end.x - start.x) as f64 / n, (end.y - start.y) as f64 / n),
            )
        } else {
            (
                Vec2::new(
                    (start.x + end.x) as f64 / 2.0,
                    (start.y + end.y) as f64 / 2.0,
                ),
                Vec2::new(0.0, 0.0),
            )
        };

        let mut samples: Vec<Rgb<u8>> = Vec::with_capacity(iterations as usize);
        for _ in 0..iterations {
            // `as u32` saturates negatives to 0 if the frame is smaller than a box.
            let (r, g, b) = utils::image::get_average_color(
                frame,
                cursor.x.round() as u32,
                cursor.y.round() as u32,
                p.sample_size.x as u32,
                p.sample_size.y as u32,
            );
            //set the sample for this edge and index
            samples.push(Rgb([r, g, b]));
            cursor = cursor + step;
        }
        return samples;
    }
}

// class FrameProcessor {
//     private:
//         int iterationsX;
//         int iterationsY;
//         double stepX;
//         double stepY;
//         cv::Mat newImage;
//         cv::Mat processingLut;
//         cv::Mat debug_output_image;
//         int paddingX;
//         int paddingY;
//         bool process1Pxl = false;
//         bool updateStep = false;

//         int debug_output = -1;

//         //these offset the start position of the frame mapping, allowing for padding on the edges of screens these are calculated from the bezel ratios
//         double offsetSX = 0.0;
//         double offsetSY = 0.0;

//         double bezelScaledX = 0.0;
//         double bezelScaledY = 0.0;
//         //bound offset will change the bounds in which it will process the frame, mainly in use for aspect ratios, so you can take out the black bars on the top and bottom of a 16:9 video
//         int boundOffsetX = 0;
//         int boundOffsetY = 0;

//         float deadzoneDecrease = 38.0;
//         int deadzoneThreshold = 70;
//         float deadzonePower = 3.0;

//     public:
//         //returns true if was able to actually process the frame

//         //v2 processing
//         bool process(cv::Mat frame){
//             if(updateStep) {
//                 updateStep = false;
//                 initStep(frame);
//             }
//             if(write_frame_proccessor_data) std::cout << "Processing Frame\n frame width: " << frame.size().width << " frame height: " << frame.size().height << "\niterationsX: " << iterationsX << " iterationsY: " << iterationsY << "\npaddingX: " << paddingX << " paddingY: " << paddingY << "\nstepX: " << stepX << " stepY: " << stepY << " New Image: " << newImage.size().width << " " << newImage.size().height << std::endl;
//             if(stepX != 0 && stepY != 0 && frame.cols > 0 && frame.rows > 0){
//                 processWidth(frame, "top");
//                 processWidth(frame, "bottom");
//                 processWidth(frame, "left");
//                 processWidth(frame, "right");
//                 postProcessing();

//                 if(process1Pxl){
//                    cv::Scalar averageColor = cv::mean(newImage);
//                 }
//                 if(debug_output >= 0 && debug_output < 120){
//                     newImage.row(0).copyTo(debug_output_image.row(debug_output));
//                     debug_output++;
//                 }
//                 return true;
//             }
//             return false;
//         }

//         void postProcessing() {
//              // Convert the image to HSV color space
//             cv::Mat hsv;
//             cv::cvtColor(newImage, hsv, cv::COLOR_BGR2HSV);
//             // Split the image into H, S, and V channels
//             std::vector<cv::Mat> channels;
//             cv::split(hsv, channels);
//             //commented out saturation for now as it isn't needed
//             // // Increase the saturation channel by a certain amount
//             // channels[1] += 30;
//             // // Ensure that the saturation values are within the valid range
//             // channels[1] = cv::min(channels[1], 255);
//             // Apply a threshold to the V channel
//             cv::LUT(channels[2], processingLut, channels[2]);
//             // Merge the channels back into one image
//             cv::merge(channels, hsv);
//             // Convert the image back to BGR color space
//             cv::cvtColor(hsv, newImage, cv::COLOR_HSV2BGR);
//         }

//         void initLut(){
//                         // Define the threshold and maximum decrease
//             int threshold = deadzoneThreshold;
//             float maxDecrease = deadzoneDecrease;

//             // Create a lookup table for the V channel adjustment
//             cv::Mat lut(1, 256, CV_8U);
//             uchar* p = lut.ptr();
//             for (int i = 0; i < 256; ++i) {
//                 if (i < threshold) {
//                     float factor = static_cast<float>(threshold - i) / threshold;
//                     float decrease = maxDecrease * std::pow(factor, deadzonePower);
//                     p[i] = static_cast<uchar>(std::max(i - static_cast<int>(decrease), 0));
//                 } else {
//                     p[i] = i;
//                 }
//             }
//             processingLut = lut;
//         }

//         void processWidth(cv::Mat frame, std::string type){
//             double centerX = 0.0;
//             double centerY = 0.0;
//             int minBoxWidth = paddingX;
//             int minBoxHeight = paddingY;
//             int boxWidth = paddingX * 2;
//             int boxHeight = paddingY * 2;
//             bool adjustedBox = false;
//             int x = 0;
//             int y = 0;
//             int iterations = 0;
//             int iOffset = 0;
//             double sx = 0;
//             double sy = 0;
//             if(type == "top"){
//                 iOffset = 0;
//                 centerX = 0.0 - offsetSX;
//                 centerY = static_cast<double>(paddingY);
//                 sx = stepX;
//                 iterations = iterationsX;
//             } else if(type == "bottom"){
//                 iOffset = iterationsX;
//                 centerX = 0.0 - offsetSX;
//                 centerY = static_cast<double>((frame.rows - 1) - paddingY);
//                 sx = stepX;
//                 iterations = iterationsX;
//             } else if(type == "left"){
//                 iOffset = iterationsX * 2;
//                 centerX = static_cast<double>(paddingX);
//                 centerY = 0.0 - offsetSY;
//                 sy = stepY;
//                 iterations = iterationsY;
//             } else if(type == "right"){
//                 iOffset = iterationsX * 2 + iterationsY;
//                 centerX = static_cast<double>((frame.cols - 1) - paddingX);
//                 centerY = 0.0 - offsetSY;
//                 sy = stepY;
//                 iterations = iterationsY;
//             }
//             int boundCol = frame.cols - 1 - boundOffsetX;
//             int boundRow = frame.rows - 1 - boundOffsetY;
//             for(int i = 0; i < iterations; i ++){
//                 if(adjustedBox){
//                     boxWidth = paddingX * 2;
//                     boxHeight = paddingY * 2;
//                     adjustedBox = false;
//                 }
//                 x = static_cast<int>(std::floor(centerX)) - boxWidth / 2;
//                 y = static_cast<int>(std::floor(centerY)) - boxHeight / 2;
//                 //keep the box within the bounds of the frame
//                 if(x < boundOffsetX){
//                     //bind the x value to 0 or the boundOffset if there is one, enabling aspect ratios or to add padding inside the frame and extend colors from inside edges
//                     boxWidth = min(max((boxWidth + x) - boundOffsetX, minBoxWidth), boundCol);
//                     x = boundOffsetX;
//                     adjustedBox = true;
//                 } else if(x + boxWidth > boundCol){
//                     //since x + boxWidth will be greater than the frame width we will subtract the difference from the boxWidth
//                     boxWidth = min(max(boxWidth - ((x + boxWidth) - boundCol), boxWidth), boundCol);
//                     x = boundCol - boxWidth;
//                     adjustedBox = true;
//                 }
//                 if(y < boundOffsetY) {
//                     boxHeight = min(max((boxHeight + y) - boundOffsetY, minBoxHeight), boundRow);
//                     y=boundOffsetY;
//                     adjustedBox = true;
//                 } else if(y + boxHeight > boundRow){
//                     boxHeight = min(max(boxHeight - ((y + boxHeight) - boundRow), boxHeight), boundRow);
//                     y = boundRow - boxHeight;
//                     adjustedBox = true;
//                 }
//                 //create the roi and get the average color
//                 cv::Rect roi(x, y, boxWidth, boxHeight);
//                 cv::Mat roiImage = frame(roi);

//                 cv::Scalar averageColor = cv::mean(roiImage); // Calculate the average color of the ROI section

//                 // Create a single-pixel image with the average color
//                 cv::Vec3b& pixel = newImage.at<cv::Vec3b>(0,i + iOffset);
//                 pixel = cv::Vec3b(averageColor[0], averageColor[1], averageColor[2]);

//                 centerX += sx;
//                 centerY += sy;
//             }
//         }

//         json getCaptureMappings(){
//             json captureMappings = {
//                 {"topS", 0}, // Add a new key-value pair to the JSON object
//                 {"topE", iterationsX - 1},
//                 {"bottomS", iterationsX},
//                 {"bottomE", iterationsX * 2 - 1},
//                 {"leftS", iterationsX * 2},
//                 {"leftE", iterationsX * 2 + iterationsY - 1},
//                 {"rightS", iterationsX * 2 + iterationsY},
//                 {"rightE", iterationsX * 2 + iterationsY * 2 - 1}
//                 };
//             return captureMappings;
//         }

//         cv::Mat getMappingsImage(){
//             cv::Mat mappingImage = cv::Mat::zeros(cv::Size(iterationsX * 2 + iterationsY * 2,1), CV_8UC3);
//             //draw the line for the top edge, Red
//             cv::line(mappingImage, cv::Point(0, 0), cv::Point(iterationsX - 1, 0), cv::Scalar(144, 1, 245), 1);
//             //draw the line for the bottom edge Yellow
//             cv::line(mappingImage, cv::Point(iterationsX, 0), cv::Point(iterationsX * 2 - 1, 0), cv::Scalar(255, 1, 120), 1);
//             //draw the line for the left edge
//             cv::line(mappingImage, cv::Point(iterationsX * 2, 0), cv::Point(iterationsX * 2 + iterationsY - 1, 0), cv::Scalar(1, 0, 142), 1);
//             //draw the line for the right edge Blue
//              cv::line(mappingImage, cv::Point(iterationsX * 2 + iterationsY, 0), cv::Point(iterationsX * 2 + iterationsY * 2 - 1, 0), cv::Scalar(254, 0, 234), 1);
//             // Darken the image
//             mappingImage *= 0.8;
//             return mappingImage;
//         }

//         void initStep(cv::Mat frame){
//             //calculate the offsetSX and offsetSY
//             offsetSX = bezelScaledX * static_cast<double>(frame.cols);
//             offsetSY = bezelScaledY * static_cast<double>(frame.rows);
//             // if(iterationsX != 0) stepX = max(std::floor((frame.cols - paddingX) / iterationsX),0);
//             //sub one from the iterations as we want it to reach the edge of the frame correctly with that amount of items and starting at 0% and ending at 100%
//             //offsetSX allows for padding to be computed around the edges of the frame.
//             if(iterationsX != 0 && iterationsX != 1) stepX = maxd(static_cast<double>(frame.cols + (offsetSX * 2)) / static_cast<double>(iterationsX - 1),0);
//             else stepX = 0.0;
//             // if(iterationsY != 0) stepY = max(std::floor((frame.rows - paddingY) / iterationsY),0);
//             if(iterationsY != 0 && iterationsY != 1) stepY = maxd(static_cast<double>(frame.rows + (offsetSY * 2)) / static_cast<double>(iterationsY - 1),0);
//             else stepY = 0.0;
//         }

//         cv::Mat getImage() {
//             return newImage;
//         }

//         json getJson() {
//             json data = {
//                     {"padding", {{"x", paddingX},{"y", paddingY}}},
//                     {"iterations", {{"x", iterationsX},{"y", iterationsY}}},
//                     {"step", {{"x", stepX},{"y", stepY}}},
//                     {"deadzone", {{"decrease", deadzoneDecrease}, {"threshold", deadzoneThreshold}, {"power", deadzonePower}}},
//                     {"process1Pxl", process1Pxl}
//                 };
//             return data;
//         }
//         void setData(json data) {
//             // paddingX
//             if(!data["padding"].is_null()){
//                 paddingX = data["padding"]["x"].is_null() ? paddingX : static_cast<int>(data["padding"]["x"]);
//                 paddingY = data["padding"]["y"].is_null() ? paddingY : static_cast<int>(data["padding"]["y"]);
//             }
//             if(!data["iterations"].is_null()){
//                 iterationsX = data["iterations"]["x"].is_null() ? iterationsX : static_cast<int>(data["iterations"]["x"]);
//                 iterationsY = data["iterations"]["y"].is_null() ? iterationsY : static_cast<int>(data["iterations"]["y"]);
//                 newImage = cv::Mat::zeros(cv::Size(iterationsX * 2 + iterationsY * 2,1), CV_8UC3);
//             }
//             if(!data["deadzone"].is_null()){
//                 deadzoneDecrease = data["deadzone"]["decrease"].is_null() ? deadzoneDecrease : static_cast<double>(data["deadzone"]["decrease"]);
//                 deadzoneThreshold = data["deadzone"]["threshold"].is_null() ? deadzoneThreshold : static_cast<int>(data["deadzone"]["threshold"]);
//                 deadzonePower = data["deadzone"]["power"].is_null() ? deadzonePower : static_cast<double>(data["deadzone"]["power"]);
//             }
//             updateStep = true;
//             // name = data["name"].is_null() ? (name.empty() ? "default" : name) : static_cast<std::string>(data["name"]);
//             // deviceType = data["device_type"].is_null() ?  deviceType : data["device_type"] == "addressable" ? 1 : 0;
//             // mode = data["mode"].is_null() ?  mode : getModeFromStr(static_cast<std::string>(data["mode"]));
//             // power = data["power"].is_null() ? power : data["power"] == "on" ? true : false;
//             // deviceName = data["device_name"].is_null() ? (deviceName) : static_cast<std::string>(data["device_name"]);
//             // //update timings
//             // animSpeed = data["animation_speed"].is_null() ? animSpeed : static_cast<long long>(data["animation_speed"]);
//             // setMappings(data);
//         }

//         void setOffset(double x, double y){
//             offsetSX = x;
//             offsetSY = y;
//         }

//         void setBezelScaled(double x, double y){
//             bezelScaledX = x;
//             bezelScaledY = y;
//             updateStep = true;
//         }

//         void setBoundOffset(int x, int y){
//             boundOffsetX = x;
//             boundOffsetY = y;
//         }

//         void startDebugImage(int type){
//             debug_output_image = cv::Mat::zeros(cv::Size(iterationsX * 2 + iterationsY * 2,120),type);
//             debug_output = 0;
//         }
//         cv::Mat stopDebugImage() {
//             debug_output = -5;
//             return debug_output_image;
//         }

//         FrameProcessor(cv::Mat frame, int inIterationsX, int inIterationsY) {
//             iterationsX = inIterationsX;
//             iterationsY = inIterationsY;
//             paddingX = 80;
//             paddingY = 80;
//             initStep(frame);
//             initLut();
//             newImage = cv::Mat::zeros(cv::Size(iterationsX * 2 + iterationsY * 2,1), frame.type());

//         }
//         FrameProcessor(){
//             iterationsX = 10;
//             iterationsY = 10;
//             stepX = 0.0;
//             stepY = 0.0;
//             newImage = cv::Mat::zeros(cv::Size(10, 10), CV_8UC3);
//             initLut();
//             paddingX = 1;
//             paddingY = 1;
//         }
// };

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 100;
    const H: u32 = 60;

    fn frame_with(paint: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
        let mut data = Vec::with_capacity((W * H * 3) as usize);
        for y in 0..H {
            for x in 0..W {
                data.extend_from_slice(&paint(x, y));
            }
        }
        data
    }

    fn params(iterations: i32) -> ProcessorParams {
        ProcessorParams::new((iterations, iterations), (10, 10), (0, 0))
    }

    #[test]
    fn all_edges_sample_flush_against_the_border() {
        // 10px white border, black interior. With the old geometry the top and
        // left edges were inset one box and read black.
        let data = frame_with(|x, y| {
            if x < 10 || y < 10 || x >= W - 10 || y >= H - 10 {
                [255, 255, 255]
            } else {
                [0, 0, 0]
            }
        });
        let frame = BufferReader::new(&data, W, H);
        for edge in [
            EdgeType::Top,
            EdgeType::Bottom,
            EdgeType::Left,
            EdgeType::Right,
        ] {
            let samples = EdgeProcessor::new(&edge).process(&frame, &params(5));
            assert_eq!(samples.len(), 5);
            assert!(
                samples.iter().all(|s| *s == Rgb([255, 255, 255])),
                "{edge:?} edge read off-border pixels: {samples:?}"
            );
        }
    }

    #[test]
    fn first_and_last_samples_reach_both_corners() {
        // Red only in the top-left and top-right 10x10 corners.
        let data = frame_with(|x, y| {
            if y < 10 && !(10..W - 10).contains(&x) {
                [255, 0, 0]
            } else {
                [0, 0, 0]
            }
        });
        let frame = BufferReader::new(&data, W, H);
        let samples = EdgeProcessor::new(&EdgeType::Top).process(&frame, &params(5));
        assert_eq!(samples.first(), Some(&Rgb([255, 0, 0])));
        assert_eq!(samples.last(), Some(&Rgb([255, 0, 0])));
        assert!(samples[1..4].iter().all(|s| *s == Rgb([0, 0, 0])));
    }

    #[test]
    fn single_iteration_samples_mid_edge() {
        let data = frame_with(|x, y| {
            if y < 10 && (45..55).contains(&x) {
                [0, 255, 0]
            } else {
                [0, 0, 0]
            }
        });
        let frame = BufferReader::new(&data, W, H);
        let samples = EdgeProcessor::new(&EdgeType::Top).process(&frame, &params(1));
        assert_eq!(samples, vec![Rgb([0, 255, 0])]);
    }

    #[test]
    fn downscaled_frame_samples_the_same_screen_area() {
        // 10px white border at full size = 5px at half size; boxes of 10
        // camera pixels must shrink to 5 so they still read only the border.
        let full = frame_with(|x, y| {
            if x < 10 || y < 10 || x >= W - 10 || y >= H - 10 {
                [255, 255, 255]
            } else {
                [0, 0, 0]
            }
        });
        let (hw, hh) = (W / 2, H / 2);
        let mut half = Vec::with_capacity((hw * hh * 3) as usize);
        for y in 0..hh {
            for x in 0..hw {
                let i = ((y * 2 * W + x * 2) * 3) as usize;
                half.extend_from_slice(&full[i..i + 3]);
            }
        }
        let frame = BufferReader::new(&half, hw, hh).with_scale(2);
        for edge in [
            EdgeType::Top,
            EdgeType::Bottom,
            EdgeType::Left,
            EdgeType::Right,
        ] {
            let samples = EdgeProcessor::new(&edge).process(&frame, &params(5));
            assert!(
                samples.iter().all(|s| *s == Rgb([255, 255, 255])),
                "{edge:?}: {samples:?}"
            );
        }
    }

    fn with_aspect(iterations: i32, width: f32, height: f32) -> ProcessorParams {
        let mut p = params(iterations);
        p.aspect_ratio = Some(crate::config::AspectRatio { width, height });
        p
    }

    #[test]
    fn picture_inset_letterbox_and_pillarbox() {
        let frame = Vec2::new(W as i32, H as i32); // 100 x 60 (5:3)
        // Wider picture (2.5:1) -> 40px tall, 10px bars top and bottom.
        let inset = with_aspect(5, 2.5, 1.0).picture_inset(frame);
        assert_eq!((inset.x, inset.y), (0, 10));
        // Square picture -> 60px wide, 20px bars left and right.
        let inset = with_aspect(5, 1.0, 1.0).picture_inset(frame);
        assert_eq!((inset.x, inset.y), (20, 0));
        // Same shape as the frame -> no bars; none set -> no bars.
        let inset = with_aspect(5, 5.0, 3.0).picture_inset(frame);
        assert_eq!((inset.x, inset.y), (0, 0));
        let inset = params(5).picture_inset(frame);
        assert_eq!((inset.x, inset.y), (0, 0));
    }

    #[test]
    fn letterboxed_picture_skips_the_bars() {
        // Black 10px bars top and bottom, red picture between.
        let data = frame_with(|_, y| {
            if !(10..H - 10).contains(&y) {
                [0, 0, 0]
            } else {
                [255, 0, 0]
            }
        });
        let frame = BufferReader::new(&data, W, H);
        let red = Rgb([255, 0, 0]);
        let full = EdgeProcessor::new(&EdgeType::Top).process(&frame, &params(5));
        assert!(full.iter().all(|s| *s == Rgb([0, 0, 0])), "{full:?}");
        let p = with_aspect(5, 2.5, 1.0);
        for edge in [
            EdgeType::Top,
            EdgeType::Bottom,
            EdgeType::Left,
            EdgeType::Right,
        ] {
            let samples = EdgeProcessor::new(&edge).process(&frame, &p);
            assert!(samples.iter().all(|s| *s == red), "{edge:?}: {samples:?}");
        }
    }

    #[test]
    fn pillarboxed_picture_skips_the_bars() {
        // Black 20px bars left and right, green picture between.
        let data = frame_with(|x, _| {
            if !(20..W - 20).contains(&x) {
                [0, 0, 0]
            } else {
                [0, 255, 0]
            }
        });
        let frame = BufferReader::new(&data, W, H);
        let p = with_aspect(5, 1.0, 1.0);
        for edge in [
            EdgeType::Top,
            EdgeType::Bottom,
            EdgeType::Left,
            EdgeType::Right,
        ] {
            let samples = EdgeProcessor::new(&edge).process(&frame, &p);
            assert!(
                samples.iter().all(|s| *s == Rgb([0, 255, 0])),
                "{edge:?}: {samples:?}"
            );
        }
    }
}
