    var h:Hollow;
    var reflected=reflected_sky(slope, covariance, transpose(frame) * v, frame,passage);
    let fresnel=clamp(reflected.w,0.0,1.0);
